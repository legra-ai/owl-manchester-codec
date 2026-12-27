use owl_structural_model::{Axiom, Entity, EntityKind, Individual};
use tokio::io::AsyncRead;

use super::frame::NamedSubject;
use super::{
    DocumentEvent, FrameList, FrameSubject, IndividualRelation, Kind, ManchesterReader,
    PropertyList, ReadError, Stage, Token, WholeClassAxiom, entity_kind, frame_clause,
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
            return self.dispatch_event(keyword.into_string(), offset).await;
        }
    }

    pub(super) async fn dispatch_event(
        &mut self,
        keyword: String,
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
                self.property_chain(subject.clone().into_iri(), offset)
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
                self.has_key(subject.clone().into_iri(), offset).await
            }
            ("DisjointUnionOf:", Stage::Frame { subject, .. })
                if subject.kind() == EntityKind::Class =>
            {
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
                self.frame_item(list, subject.clone()).await
            }
            (word, Stage::Frame { subject, .. }) if frame_clause(subject.kind(), word) => {
                Err(ReadError::Unsupported { keyword, offset })
            }
            _ => Err(ReadError::Syntax {
                expected: self.stage.expected(),
                offset,
            }),
        }
    }

    pub(super) async fn frame_start(
        &mut self,
        kind: EntityKind,
    ) -> Result<Option<DocumentEvent>, ReadError> {
        let token = self.required("frame subject").await?;
        let subject = match kind {
            EntityKind::NamedIndividual => match self.resolve_individual(token, "Individual:")? {
                Individual::Named(iri) => FrameSubject::named(kind, iri),
                Individual::Anonymous(blank) => FrameSubject::Anonymous(blank),
            },
            EntityKind::Datatype => FrameSubject::named(kind, self.resolve_datatype(token)?),
            _ => FrameSubject::named(kind, self.resolve_iri(token)?),
        };
        let declaration = match &subject {
            FrameSubject::Named(NamedSubject { kind, iri }) => Some(DocumentEvent::Axiom(
                Box::new(Axiom::declaration(Entity::new(*kind, iri.clone()))),
            )),
            FrameSubject::Anonymous(_) => None,
        };
        self.stage = Stage::Frame {
            subject,
            next: None,
            datatype_defined: false,
        };
        Ok(declaration)
    }
}
