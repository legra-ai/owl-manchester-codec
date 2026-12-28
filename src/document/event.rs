use owl_structural_model::EntityKind;
use tokio::io::AsyncRead;

use super::{
    DocumentEvent, FrameList, GrammarDeviation, IndividualRelation, Kind, ManchesterReader,
    PropertyList, ReadError, Stage, Token, WholeClassAxiom, entity_kind, frame_clause, lexer::Word,
    operand::COMPLEX_START,
};

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    pub(super) async fn event(&mut self) -> Result<DocumentEvent, ReadError> {
        loop {
            if let Stage::OntologyAnnotations { next: true } = self.stage {
                self.lexer.start_event_at_next();
                return self.ontology_annotation().await;
            }
            if let Stage::Frame {
                subject,
                next: Some(clause),
                ..
            } = &self.stage
            {
                self.lexer.start_event_at_next();
                return self.frame_item(*clause, subject.clone()).await;
            }
            let token = match self.lookahead.take() {
                Some(token) => Some(token),
                None => self.lexer.next().await?,
            };
            self.lexer.start_clause();
            let Some(Token {
                kind: Kind::Word(keyword),
                offset,
            }) = token
            else {
                if token.is_none() && self.stage != Stage::Prefixes {
                    self.stage = Stage::Done;
                    self.lexer.start_event_at_end();
                    return Ok(DocumentEvent::End);
                }
                return Err(ReadError::Syntax {
                    expected: self.stage.expected(),
                    offset: token.map_or_else(|| self.lexer.offset(), |token| token.offset),
                });
            };
            if matches!(
                self.stage,
                Stage::Imports
                    | Stage::OntologyAnnotations { .. }
                    | Stage::Frame { .. }
                    | Stage::Miscellaneous
            ) && let Some(kind) = entity_kind(&keyword)
            {
                if let Some(event) = self.frame_start(kind).await? {
                    return Ok(event);
                }
                continue;
            }
            return self.dispatch_event(keyword, offset).await;
        }
    }

    pub(super) async fn dispatch_event(
        &mut self,
        keyword: Word,
        offset: usize,
    ) -> Result<DocumentEvent, ReadError> {
        match (keyword.as_str(), &self.stage) {
            ("Prefix:", Stage::Prefixes) => self.prefix().await,
            ("Ontology:", Stage::Prefixes) => self.ontology().await,
            ("Import:", Stage::Imports) => {
                let token = self.required("import IRI").await?;
                Ok(DocumentEvent::Import(self.resolve_iri(token)?))
            }
            ("SubPropertyChain:", Stage::Frame { subject, .. })
                if subject.kind() == EntityKind::ObjectProperty =>
            {
                self.property_chain(subject.clone().into_object_property(), offset)
                    .await
            }
            (
                "EquivalentTo:",
                Stage::Frame {
                    subject,
                    datatype_defined,
                    ..
                },
            ) if subject.kind() == EntityKind::Datatype => {
                if *datatype_defined {
                    return Err(ReadError::Syntax {
                        expected: "at most one EquivalentTo: clause per datatype frame",
                        offset,
                    });
                }
                self.datatype_definition(subject.clone().into_iri()).await
            }
            ("HasKey:", Stage::Frame { subject, .. }) if subject.kind() == EntityKind::Class => {
                self.has_key(subject.clone(), offset).await
            }
            ("DisjointUnionOf:", Stage::Frame { subject, .. })
                if subject.kind() == EntityKind::Class =>
            {
                if subject.is_expression() {
                    return Err(ReadError::Syntax {
                        expected: "class name as the subject of DisjointUnionOf:",
                        offset,
                    });
                }
                self.whole_class_axiom(
                    WholeClassAxiom::DisjointUnion(subject.clone().into_iri()),
                    offset,
                )
                .await
            }
            (
                "EquivalentClasses:",
                Stage::Imports
                | Stage::OntologyAnnotations { .. }
                | Stage::Frame { .. }
                | Stage::Miscellaneous,
            ) => {
                self.whole_class_axiom(WholeClassAxiom::EquivalentClasses, offset)
                    .await
            }
            (
                "DisjointClasses:",
                Stage::Imports
                | Stage::OntologyAnnotations { .. }
                | Stage::Frame { .. }
                | Stage::Miscellaneous,
            ) => {
                self.whole_class_axiom(WholeClassAxiom::DisjointClasses, offset)
                    .await
            }
            ("Annotations:", Stage::Imports | Stage::OntologyAnnotations { .. }) => {
                self.ontology_annotation().await
            }
            (
                word,
                Stage::Imports
                | Stage::OntologyAnnotations { .. }
                | Stage::Frame { .. }
                | Stage::Miscellaneous,
            ) if let Some(relation) = IndividualRelation::miscellaneous(word) => {
                self.whole_individual_relation(relation, offset).await
            }
            (
                word,
                Stage::Imports
                | Stage::OntologyAnnotations { .. }
                | Stage::Frame { .. }
                | Stage::Miscellaneous,
            ) if let Some(list) = PropertyList::parse(word) => {
                self.property_list(list, offset).await
            }
            (word, Stage::Frame { subject, .. })
                if let Some(list) = FrameList::parse(subject.kind(), word) =>
            {
                if list == FrameList::Annotations && subject.is_expression() {
                    return Err(ReadError::Syntax {
                        expected: "name as the subject of Annotations:",
                        offset,
                    });
                }
                self.frame_item(list, subject.clone()).await
            }
            (word, Stage::Frame { subject, .. }) if frame_clause(subject.kind(), word) => {
                Err(ReadError::Unsupported {
                    keyword: keyword.into_string(),
                    offset,
                })
            }
            // Nothing but the subject was read before such a word.
            (word, Stage::Frame { subject, .. })
                if subject.kind() == EntityKind::Class && COMPLEX_START.contains(&word) =>
            {
                Err(ReadError::OwlApiForm {
                    construct: GrammarDeviation::ClassExpressionFrame,
                    offset,
                })
            }
            _ => Err(self
                .unread_construct(&keyword, offset)
                .unwrap_or(ReadError::Syntax {
                    expected: self.stage.expected(),
                    offset,
                })),
        }
    }
}
