use iri_rfc3987::Iri;
use owl_structural_model::{
    Axiom, AxiomAnnotations, BlankNodeId, EntityKind, Individual, ObjectPropertyExpression,
};
use tokio::io::AsyncRead;

use super::lexer::WordForm;
use super::{
    DocumentEvent, Kind, ManchesterReader, ReadError, Stage, Token,
    annotation::IndividualOrLiteral, operand::AnnotatedClass, unannotated_list_operand,
};
use crate::{NameRole, literal::BooleanLiteral};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum IndividualRelation {
    Same,
    Different,
}

impl IndividualRelation {
    pub(super) fn miscellaneous(word: &str) -> Option<Self> {
        match word {
            "SameIndividual:" => Some(Self::Same),
            "DifferentIndividuals:" => Some(Self::Different),
            _ => None,
        }
    }

    fn axiom(self, operands: Vec<Individual>) -> Axiom {
        match self {
            Self::Same => Axiom::same_individual(operands),
            Self::Different => Axiom::different_individuals(operands),
        }
        .expect("an individual relation contains at least two source operands")
    }
}

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    pub(super) async fn individual_type(
        &mut self,
        subject: Individual,
    ) -> Result<(Axiom, Option<Token>), ReadError> {
        let AnnotatedClass {
            annotations,
            class,
            boundary,
        } = self
            .class_operand("Types:", Some(EntityKind::NamedIndividual))
            .await?;
        Ok((
            Axiom::class_assertion(class, subject).with_annotations(annotations),
            boundary,
        ))
    }

    pub(super) async fn individual_fact(
        &mut self,
        subject: Individual,
    ) -> Result<(Axiom, Option<Token>), ReadError> {
        let token = self.required("fact property IRI").await?;
        let (annotations, token) = self
            .leading_axiom_annotations(token, "fact property IRI")
            .await?;
        let negative = matches!(&token.kind, Kind::Word(word) if word == "not");
        let mut property_offset = token.offset;
        let property = if negative {
            let token = self.required("fact property IRI after not").await?;
            property_offset = token.offset;
            self.resolve_iri(token)?
        } else {
            self.resolve_iri(token)?
        };
        let token = self.required("fact individual or literal").await?;
        let boolean = matches!(&token.kind, Kind::Word(word) if BooleanLiteral::of(word).is_some());
        if boolean && self.asks_outside() {
            Box::pin(self.ask_for_property(&property, property_offset)).await?;
        }
        let value = if boolean && self.takes_individuals(&property) {
            let target = self.resolve_individual(token, "anonymous fact individual");
            IndividualOrLiteral::Individual(target?)
        } else {
            self.individual_or_literal(token, "anonymous fact individual")
                .await?
        };
        let axiom = match value {
            IndividualOrLiteral::Individual(target) => {
                let property = ObjectPropertyExpression::named(property);
                if negative {
                    Axiom::negative_object_property_assertion(property, subject, target)
                } else {
                    Axiom::object_property_assertion(property, subject, target)
                }
            }
            IndividualOrLiteral::Literal(literal) => {
                if negative {
                    Axiom::negative_data_property_assertion(property, subject, literal)
                } else {
                    Axiom::data_property_assertion(property, subject, literal)
                }
            }
        };
        Ok((
            axiom.with_annotations(annotations),
            self.lexer.next().await?,
        ))
    }

    /// Whether `property` is known to be an object property, so that its
    /// facts have no literals.
    fn takes_individuals(&mut self, property: &Iri<String>) -> bool {
        self.class_expressions.is_some()
            && self.has_role(property, NameRole::ObjectProperty)
            && !self.has_role(property, NameRole::DataProperty)
    }

    pub(super) async fn individual_relation(
        &mut self,
        relation: IndividualRelation,
        subject: Individual,
    ) -> Result<(Axiom, Option<Token>), ReadError> {
        let (annotations, operand) = self.individual_operand().await?;
        let boundary = self.lexer.next().await?;
        Ok((
            relation
                .axiom(vec![subject, operand])
                .with_annotations(annotations),
            boundary,
        ))
    }

    pub(super) async fn whole_individual_relation(
        &mut self,
        relation: IndividualRelation,
        offset: usize,
    ) -> Result<DocumentEvent, ReadError> {
        let limit = self.axiom_operand_limit.get();
        let mut operands = Vec::new();
        let mut axiom_annotations = AxiomAnnotations::empty();
        loop {
            if operands.len() == limit {
                return Err(ReadError::AxiomOperandLimit { limit, offset });
            }
            let start = self.lexer.start_item();
            let (annotations, operand) = self.individual_operand().await?;
            if operands.is_empty() {
                axiom_annotations = annotations;
            } else {
                unannotated_list_operand(&annotations, start)?;
            }
            operands.push(operand);
            let boundary = self.lexer.next().await?;
            if !self.list_continues(boundary, None)? {
                break;
            }
        }
        if operands.len() < 2 {
            return Err(ReadError::Syntax {
                expected: "at least two individual operands",
                offset,
            });
        }
        self.stage = Stage::Miscellaneous;
        Ok(DocumentEvent::Axiom(Box::new(
            relation.axiom(operands).with_annotations(axiom_annotations),
        )))
    }

    async fn individual_operand(&mut self) -> Result<(AxiomAnnotations, Individual), ReadError> {
        let (annotations, token) = self.annotated_token("individual operand").await?;
        let individual = self.resolve_individual(token, "anonymous relation individual")?;
        Ok((annotations, individual))
    }

    pub(super) fn resolve_individual(
        &mut self,
        token: Token,
        anonymous_keyword: &'static str,
    ) -> Result<Individual, ReadError> {
        if let Kind::Word(word) = &token.kind
            && word.form() == WordForm::Blank
        {
            // The lexer read the label as a blank node label.
            let label = &word[2..];
            let offset = token.offset;
            let invalid_label = || ReadError::Syntax {
                expected: "anonymous individual label",
                offset,
            };
            let scope = self
                .blank_scope
                .clone()
                .ok_or_else(|| ReadError::Unsupported {
                    keyword: anonymous_keyword.to_owned(),
                    offset,
                })?;
            self.check_iri_limit(scope.as_str().len(), offset)?;
            self.charge(scope.as_str().len().saturating_add(label.len()), offset)?;
            return BlankNodeId::try_new(scope, label.to_owned())
                .map(Individual::anonymous)
                .map_err(|_| invalid_label());
        }
        self.resolve_iri(token).map(Individual::named)
    }
}
