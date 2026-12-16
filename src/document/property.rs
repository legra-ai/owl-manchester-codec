use iri_rfc3987::Iri;
use owl_structural_model::{Axiom, DataRange, EntityKind, ObjectPropertyExpression};
use tokio::io::AsyncRead;

use super::{Kind, ManchesterReader, ReadError, Token, resolve_document_name};
use crate::parse_data_range;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PropertyDescriptionClause {
    ObjectDomain,
    ObjectRange,
    DataDomain,
    DataRange,
}

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    pub(super) async fn property_description(
        &mut self,
        clause: PropertyDescriptionClause,
        subject: Iri<String>,
    ) -> Result<(Axiom, Option<Token>), ReadError> {
        use PropertyDescriptionClause::*;
        let (keyword, frame) = match clause {
            ObjectDomain => ("Domain:", EntityKind::ObjectProperty),
            ObjectRange => ("Range:", EntityKind::ObjectProperty),
            DataDomain => ("Domain:", EntityKind::DataProperty),
            DataRange => {
                let (range, boundary) = self.data_range_operand().await?;
                return Ok((Axiom::data_property_range(subject, range), boundary));
            }
        };
        let (description, boundary) = self.class_operand(keyword, Some(frame)).await?;
        let axiom = match clause {
            ObjectDomain => {
                Axiom::object_property_domain(ObjectPropertyExpression::named(subject), description)
            }
            ObjectRange => {
                Axiom::object_property_range(ObjectPropertyExpression::named(subject), description)
            }
            DataDomain => Axiom::data_property_domain(subject, description),
            DataRange => unreachable!("data property ranges use the data range grammar"),
        };
        Ok((axiom, boundary))
    }

    async fn data_range_operand(&mut self) -> Result<(DataRange, Option<Token>), ReadError> {
        const KEYWORD: &str = "Range:";
        if self.class_expressions.is_some() {
            let (operand, limits) = self
                .capture_expression_operand(KEYWORD, Some(EntityKind::DataProperty))
                .await?;
            let range = parse_data_range(&operand.source, limits, |name, _| {
                resolve_document_name(&self.prefixes, name)
            })
            .map_err(|error| ReadError::DataRange {
                offset: operand.offset,
                error,
            })?;
            return Ok((range, operand.boundary));
        }

        let token = self.required("named datatype").await?;
        if matches!(&token.kind, Kind::OpenGroup | Kind::OpenEnumeration)
            || matches!(&token.kind, Kind::Word(word) if matches!(word.as_str(), "not" | "Annotations:"))
        {
            return Err(ReadError::Unsupported {
                keyword: KEYWORD.to_owned(),
                offset: token.offset,
            });
        }
        let range = DataRange::datatype(self.resolve_datatype(token)?);
        let boundary = self.lexer.next().await?;
        if let Some(token) = &boundary
            && (matches!(&token.kind, Kind::OpenFacet)
                || matches!(&token.kind, Kind::Word(word) if matches!(word.as_str(), "and" | "or")))
        {
            return Err(ReadError::Unsupported {
                keyword: KEYWORD.to_owned(),
                offset: token.offset,
            });
        }
        Ok((range, boundary))
    }
}
