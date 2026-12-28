use iri_rfc3987::Iri;
use owl_structural_model::{Axiom, AxiomAnnotations, ClassExpression, EntityKind};
use tokio::io::AsyncRead;

use super::frame::UnnamedSubject;
use super::{
    AnnotatedClass, AnnotationPropertyClause, DocumentEvent, FrameList, FrameSubject, Kind,
    ManchesterReader, ReadError, Stage, Token, WholeClassAxiom, frame_clause, ontology_body,
};

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    pub(super) async fn frame_item(
        &mut self,
        list: FrameList,
        subject: FrameSubject,
    ) -> Result<DocumentEvent, ReadError> {
        let kind = Some(subject.kind());
        let (axiom, boundary) = match list {
            FrameList::Class(clause) => {
                let AnnotatedClass {
                    annotations,
                    class,
                    boundary,
                } = self.class_operand(clause.spelling(), kind).await?;
                let subject = self.class_subject(subject)?;
                (
                    clause.axiom(subject, class).with_annotations(annotations),
                    boundary,
                )
            }
            FrameList::PropertyDescription(clause) => {
                self.property_description(clause, subject).await?
            }
            FrameList::PropertyRelation(relation) => {
                let axiom = self.property_relation(relation, subject).await?;
                (axiom, self.lexer.next().await?)
            }
            FrameList::PropertyCharacteristic => self.property_characteristic(subject).await?,
            FrameList::IndividualType => self.individual_type(subject.into_individual()).await?,
            FrameList::IndividualFact => self.individual_fact(subject.into_individual()).await?,
            FrameList::IndividualRelation(relation) => {
                self.individual_relation(relation, subject.into_individual())
                    .await?
            }
            FrameList::Annotations => {
                let annotation = self.annotation_item(&mut 0).await?;
                let axiom = Axiom::annotation_assertion(
                    annotation.property,
                    subject.into_annotation_subject(),
                    annotation.value,
                )
                .with_annotations(annotation.annotations);
                (axiom, self.lexer.next().await?)
            }
            FrameList::AnnotationProperty(clause) => {
                let axiom = self
                    .annotation_property_clause(clause, subject.into_iri())
                    .await?;
                (axiom, self.lexer.next().await?)
            }
        };
        let next = self.list_continues(boundary, kind)?.then_some(list);
        let Stage::Frame { next: pending, .. } = &mut self.stage else {
            unreachable!("frame item requires an active frame");
        };
        *pending = next;
        Ok(DocumentEvent::Axiom(Box::new(axiom)))
    }

    pub(super) async fn whole_class_axiom(
        &mut self,
        form: WholeClassAxiom,
        offset: usize,
    ) -> Result<DocumentEvent, ReadError> {
        let frame = matches!(&form, WholeClassAxiom::DisjointUnion(_)).then_some(EntityKind::Class);
        let limit = self.axiom_operand_limit.get();
        let mut operands = Vec::new();
        let mut axiom_annotations = AxiomAnnotations::empty();
        loop {
            if operands.len() == limit {
                return Err(ReadError::AxiomOperandLimit { limit, offset });
            }
            let start = self.lexer.start_item();
            let AnnotatedClass {
                annotations,
                class,
                boundary,
            } = self.class_operand(form.spelling(), frame).await?;
            if operands.is_empty() {
                // The grammar places the list annotations before the first operand.
                axiom_annotations = annotations;
            } else {
                unannotated_list_operand(&annotations, start)?;
            }
            operands.push(class);
            if !self.list_continues(boundary, frame)? {
                break;
            }
        }
        if operands.len() < 2 {
            return Err(ReadError::Syntax {
                expected: "at least two class operands",
                offset,
            });
        }
        let axiom = match form {
            WholeClassAxiom::DisjointUnion(class) => Axiom::disjoint_union(class, operands),
            WholeClassAxiom::EquivalentClasses => Axiom::equivalent_classes(operands),
            WholeClassAxiom::DisjointClasses => Axiom::disjoint_classes(operands),
        }
        .expect("a checked whole-class list contains at least two source operands")
        .with_annotations(axiom_annotations);
        // A miscellaneous axiom ends the previous frame. A disjoint union is
        // a class-frame clause, so later clauses keep the same subject.
        if frame.is_none() {
            self.stage = Stage::Miscellaneous;
        }
        Ok(DocumentEvent::Axiom(Box::new(axiom)))
    }

    pub(super) async fn annotation_property_clause(
        &mut self,
        clause: AnnotationPropertyClause,
        subject: Iri<String>,
    ) -> Result<Axiom, ReadError> {
        let (annotations, token) = self
            .annotated_token("annotation property clause IRI")
            .await?;
        // A range IRI may use a datatype keyword such as `integer`, as in
        // the specification's own annotation property frame example.
        let target = match clause {
            AnnotationPropertyClause::Range => self.resolve_datatype(token)?,
            _ => self.resolve_iri(token)?,
        };
        let axiom = match clause {
            AnnotationPropertyClause::Domain => Axiom::annotation_property_domain(subject, target),
            AnnotationPropertyClause::Range => Axiom::annotation_property_range(subject, target),
            AnnotationPropertyClause::SubPropertyOf => {
                Axiom::sub_annotation_property_of(subject, target)
            }
        };
        Ok(axiom.with_annotations(annotations))
    }

    pub(super) fn list_continues(
        &mut self,
        boundary: Option<Token>,
        frame: Option<EntityKind>,
    ) -> Result<bool, ReadError> {
        match boundary {
            None => Ok(false),
            Some(Token {
                kind: Kind::Comma, ..
            }) => Ok(true),
            Some(Token {
                kind: Kind::Word(word),
                offset,
            }) if ontology_body(&word) || frame.is_some_and(|kind| frame_clause(kind, &word)) => {
                self.lookahead = Some(Token {
                    kind: Kind::Word(word),
                    offset,
                });
                Ok(false)
            }
            Some(token) => Err(self.unread_token(&token).unwrap_or(ReadError::Syntax {
                expected: "comma, next clause or frame, or end of document",
                offset: token.offset,
            })),
        }
    }

    /// The class that a frame is about, for one more axiom.
    #[inline]
    pub(super) fn class_subject(
        &mut self,
        subject: FrameSubject,
    ) -> Result<ClassExpression, ReadError> {
        match subject {
            FrameSubject::Unnamed(unnamed) => match *unnamed {
                UnnamedSubject::Expression { class, bytes } => {
                    self.charge(bytes, self.lexer.offset())?;
                    Ok(class)
                }
                UnnamedSubject::Inverse(_) => unreachable!("a class frame is about a class"),
            },
            named => Ok(ClassExpression::named(named.into_iri())),
        }
    }
}

/// Refuse annotations on a later operand of a list that one axiom annotates.
pub(super) fn unannotated_list_operand(
    annotations: &AxiomAnnotations,
    offset: usize,
) -> Result<(), ReadError> {
    if annotations.is_empty() {
        return Ok(());
    }
    Err(ReadError::Syntax {
        expected: "annotations only before the first list operand",
        offset,
    })
}
