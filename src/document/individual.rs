use iri_rfc3987::Iri;
use owl_structural_model::{Axiom, EntityKind, Individual};
use tokio::io::AsyncRead;

use super::{DocumentEvent, Kind, ManchesterReader, ReadError, Stage, Token};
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

    pub(super) async fn individual_relation(
        &mut self,
        relation: IndividualRelation,
        subject: Iri<String>,
    ) -> Result<(Axiom, Option<Token>), ReadError> {
        let operand = self.named_individual_operand().await?;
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
            operands.push(self.named_individual_operand().await?);
            let boundary = self.lexer.next().await?;
            if !self.list_continues(boundary, None)? {
                break;
            }
        }
        if operands.len() < 2 {
            return Err(ReadError::Syntax {
                expected: "at least two named individual operands",
                offset,
            });
        }
        self.stage = Stage::Miscellaneous;
        Ok(DocumentEvent::Axiom(Box::new(relation.axiom(operands))))
    }

    async fn named_individual_operand(&mut self) -> Result<Individual, ReadError> {
        let token = self.required("named individual operand").await?;
        if let Kind::Word(word) = &token.kind
            && (word == "Annotations:" || word.strip_prefix("_:").is_some_and(valid_local_name))
        {
            return Err(ReadError::Unsupported {
                keyword: word.clone(),
                offset: token.offset,
            });
        }
        self.resolve_iri(token).map(Individual::named)
    }
}
