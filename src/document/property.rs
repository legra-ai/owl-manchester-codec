use iri_rfc3987::Iri;
use owl_structural_model::{
    Axiom, DataRange, Entity, EntityKind, ObjectPropertyChain, ObjectPropertyExpression,
    SubObjectPropertyExpression,
};
use tokio::io::AsyncRead;

use super::{
    DocumentEvent, Kind, ManchesterReader, ReadError, Stage, Token, resolve_document_name,
};
use crate::parse_data_range;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PropertyDescriptionClause {
    ObjectDomain,
    ObjectRange,
    DataDomain,
    DataRange,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PropertyRelation {
    SubPropertyOf,
    EquivalentTo,
    DisjointWith,
    InverseOf,
}

impl PropertyRelation {
    fn spelling(self) -> &'static str {
        match self {
            Self::SubPropertyOf => "SubPropertyOf:",
            Self::EquivalentTo => "EquivalentTo:",
            Self::DisjointWith => "DisjointWith:",
            Self::InverseOf => "InverseOf:",
        }
    }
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
                let (range, boundary) = self
                    .data_range_operand("Range:", EntityKind::DataProperty)
                    .await?;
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

    pub(super) async fn property_relation(
        &mut self,
        relation: PropertyRelation,
        entity: &Entity,
    ) -> Result<Axiom, ReadError> {
        use PropertyRelation::*;
        let token = self
            .unannotated_property_item(relation.spelling(), "property operand")
            .await?;
        if entity.kind() == EntityKind::DataProperty {
            if matches!(&token.kind, Kind::Word(word) if word == "inverse") {
                return Err(ReadError::Syntax {
                    expected: "named data property",
                    offset: token.offset,
                });
            }
            let subject = entity.iri().clone();
            let operand = self.resolve_iri(token)?;
            return Ok(match relation {
                SubPropertyOf => Axiom::sub_data_property_of(subject, operand),
                EquivalentTo => Axiom::equivalent_data_properties(vec![subject, operand])
                    .expect("binary relation supplies two operands"),
                DisjointWith => Axiom::disjoint_data_properties(vec![subject, operand])
                    .expect("binary relation supplies two operands"),
                InverseOf => unreachable!("InverseOf is an object property clause"),
            });
        }
        let subject = ObjectPropertyExpression::named(entity.iri().clone());
        let operand = self.object_property_operand(token).await?;
        Ok(match relation {
            SubPropertyOf => Axiom::sub_object_property_of(
                SubObjectPropertyExpression::Property(subject),
                operand,
            ),
            EquivalentTo => Axiom::equivalent_object_properties(vec![subject, operand])
                .expect("binary relation supplies two operands"),
            DisjointWith => Axiom::disjoint_object_properties(vec![subject, operand])
                .expect("binary relation supplies two operands"),
            InverseOf => Axiom::inverse_object_properties(subject, operand),
        })
    }

    pub(super) async fn property_characteristic(
        &mut self,
        entity: &Entity,
    ) -> Result<(Axiom, Option<Token>), ReadError> {
        let token = self
            .unannotated_property_item("Characteristics:", "property characteristic")
            .await?;
        let expected = if entity.kind() == EntityKind::DataProperty {
            "Functional data property characteristic"
        } else {
            "object property characteristic"
        };
        let Kind::Word(word) = token.kind else {
            return Err(ReadError::Syntax {
                expected,
                offset: token.offset,
            });
        };
        if entity.kind() == EntityKind::DataProperty {
            if word != "Functional" {
                return Err(ReadError::Syntax {
                    expected,
                    offset: token.offset,
                });
            }
            let boundary = self.lexer.next().await?;
            if let Some(Token {
                kind: Kind::Comma,
                offset,
            }) = boundary
            {
                return Err(ReadError::Syntax {
                    expected: "one Functional characteristic",
                    offset,
                });
            }
            return Ok((
                Axiom::functional_data_property(entity.iri().clone()),
                boundary,
            ));
        }
        let property = ObjectPropertyExpression::named(entity.iri().clone());
        let axiom = match word.as_str() {
            "Functional" => Axiom::functional_object_property(property),
            "InverseFunctional" => Axiom::inverse_functional_object_property(property),
            "Reflexive" => Axiom::reflexive_object_property(property),
            "Irreflexive" => Axiom::irreflexive_object_property(property),
            "Symmetric" => Axiom::symmetric_object_property(property),
            "Asymmetric" => Axiom::asymmetric_object_property(property),
            "Transitive" => Axiom::transitive_object_property(property),
            _ => {
                return Err(ReadError::Syntax {
                    expected,
                    offset: token.offset,
                });
            }
        };
        Ok((axiom, self.lexer.next().await?))
    }

    pub(super) async fn property_chain(
        &mut self,
        property: Iri<String>,
        offset: usize,
    ) -> Result<DocumentEvent, ReadError> {
        let limit = self.axiom_operand_limit.get();
        let mut members = Vec::new();
        loop {
            if members.len() == limit {
                return Err(ReadError::AxiomOperandLimit { limit, offset });
            }
            let token = self
                .unannotated_property_item("SubPropertyChain:", "chain property")
                .await?;
            members.push(self.object_property_operand(token).await?);
            let boundary = self.lexer.next().await?;
            if matches!(&boundary, Some(Token { kind: Kind::Word(word), .. }) if word == "o") {
                continue;
            }
            if let Some(Token {
                kind: Kind::Comma,
                offset,
            }) = boundary
            {
                return Err(ReadError::Syntax {
                    expected: "chain composition 'o' or clause boundary",
                    offset,
                });
            }
            self.list_continues(boundary, Some(EntityKind::ObjectProperty))?;
            break;
        }
        if members.len() < 2 {
            return Err(ReadError::Syntax {
                expected: "at least two chain properties",
                offset,
            });
        }
        let chain = ObjectPropertyChain::try_new(members)
            .expect("checked chain has at least two source members");
        Ok(DocumentEvent::Axiom(Box::new(
            Axiom::sub_object_property_of(
                SubObjectPropertyExpression::Chain(chain),
                ObjectPropertyExpression::named(property),
            ),
        )))
    }

    async fn unannotated_property_item(
        &mut self,
        keyword: &'static str,
        expected: &'static str,
    ) -> Result<Token, ReadError> {
        let token = self.required(expected).await?;
        if matches!(&token.kind, Kind::Word(word) if word == "Annotations:") {
            return Err(ReadError::Unsupported {
                keyword: keyword.to_owned(),
                offset: token.offset,
            });
        }
        Ok(token)
    }

    async fn object_property_operand(
        &mut self,
        token: Token,
    ) -> Result<ObjectPropertyExpression, ReadError> {
        let (iri, inverse, _) = self.property_iri(token).await?;
        Ok(if inverse {
            ObjectPropertyExpression::inverse_of(iri)
        } else {
            ObjectPropertyExpression::named(iri)
        })
    }

    pub(super) async fn property_iri(
        &mut self,
        token: Token,
    ) -> Result<(Iri<String>, bool, usize), ReadError> {
        let inverse = matches!(&token.kind, Kind::Word(word) if word == "inverse");
        let token = if inverse {
            self.required("inverse object property IRI").await?
        } else {
            token
        };
        let offset = token.offset;
        Ok((self.resolve_iri(token)?, inverse, offset))
    }

    pub(super) async fn datatype_definition(
        &mut self,
        datatype: Iri<String>,
    ) -> Result<DocumentEvent, ReadError> {
        let kind = EntityKind::Datatype;
        let (range, boundary) = self.data_range_operand("EquivalentTo:", kind).await?;
        let boundary_offset = boundary.as_ref().map(|token| token.offset);
        if self.list_continues(boundary, Some(kind))? {
            return Err(ReadError::Syntax {
                expected: "one data range for the datatype definition",
                offset: boundary_offset.expect("a list continuation has a comma"),
            });
        }
        let Stage::Frame {
            datatype_defined, ..
        } = &mut self.stage
        else {
            unreachable!("datatype definition requires an active frame");
        };
        *datatype_defined = true;
        Ok(DocumentEvent::Axiom(Box::new(Axiom::datatype_definition(
            datatype, range,
        ))))
    }

    async fn data_range_operand(
        &mut self,
        keyword: &'static str,
        frame: EntityKind,
    ) -> Result<(DataRange, Option<Token>), ReadError> {
        if self.class_expressions.is_some() {
            let (operand, limits) = self
                .capture_expression_operand(keyword, Some(frame))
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
                keyword: keyword.to_owned(),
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
                keyword: keyword.to_owned(),
                offset: token.offset,
            });
        }
        Ok((range, boundary))
    }
}
