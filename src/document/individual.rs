use iri_rfc3987::Iri;
use owl_structural_model::{Axiom, BlankNodeId, EntityKind, Individual, ObjectPropertyExpression};
use tokio::io::AsyncRead;

use super::{
    DocumentEvent, Kind, ManchesterReader, ReadError, Stage, Token, annotation::IndividualOrLiteral,
};
use crate::valid_local_name;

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
        subject: Iri<String>,
    ) -> Result<(Axiom, Option<Token>), ReadError> {
        let (class, boundary) = self
            .class_operand("Types:", Some(EntityKind::NamedIndividual))
            .await?;
        Ok((
            Axiom::class_assertion(class, Individual::named(subject)),
            boundary,
        ))
    }

    pub(super) async fn individual_fact(
        &mut self,
        subject: Iri<String>,
    ) -> Result<(Axiom, Option<Token>), ReadError> {
        let token = self.required("fact property IRI").await?;
        let (annotations, token) = self
            .leading_axiom_annotations(token, "fact property IRI")
            .await?;
        let negative = matches!(&token.kind, Kind::Word(word) if word == "not");
        let property = if negative {
            let token = self.required("fact property IRI after not").await?;
            self.resolve_iri(token)?
        } else {
            self.resolve_iri(token)?
        };
        let token = self.required("fact individual or literal").await?;
        let value = self
            .individual_or_literal(token, "anonymous fact individual")
            .await?;
        let subject = Individual::named(subject);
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

    pub(super) async fn individual_relation(
        &mut self,
        relation: IndividualRelation,
        subject: Iri<String>,
    ) -> Result<(Axiom, Option<Token>), ReadError> {
        let operand = self.individual_operand().await?;
        let boundary = self.lexer.next().await?;
        Ok((
            relation.axiom(vec![Individual::named(subject), operand]),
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
        loop {
            if operands.len() == limit {
                return Err(ReadError::AxiomOperandLimit { limit, offset });
            }
            operands.push(self.individual_operand().await?);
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
        Ok(DocumentEvent::Axiom(Box::new(relation.axiom(operands))))
    }

    async fn individual_operand(&mut self) -> Result<Individual, ReadError> {
        let token = self.required("individual operand").await?;
        if let Kind::Word(word) = &token.kind
            && word == "Annotations:"
        {
            return Err(ReadError::Unsupported {
                keyword: word.clone(),
                offset: token.offset,
            });
        }
        self.resolve_individual(token, "anonymous relation individual")
    }

    pub(super) fn resolve_individual(
        &self,
        token: Token,
        anonymous_keyword: &'static str,
    ) -> Result<Individual, ReadError> {
        if let Kind::Word(word) = &token.kind
            && let Some(label) = word.strip_prefix("_:")
        {
            let offset = token.offset;
            let invalid_label = || ReadError::Syntax {
                expected: "anonymous individual label",
                offset,
            };
            if !valid_local_name(label) {
                return Err(invalid_label());
            }
            let scope = self
                .blank_scope
                .as_ref()
                .ok_or_else(|| ReadError::Unsupported {
                    keyword: anonymous_keyword.to_owned(),
                    offset,
                })?;
            self.check_iri_limit(scope.as_str().len(), offset)?;
            return BlankNodeId::try_new(scope.clone(), label.to_owned())
                .map(Individual::anonymous)
                .map_err(|_| invalid_label());
        }
        self.resolve_iri(token).map(Individual::named)
    }
}
