use iri_rfc3987::Iri;
use owl_structural_model::{
    Axiom, AxiomAnnotations, DataRange, EntityKind, ObjectPropertyChain, ObjectPropertyExpression,
    SubObjectPropertyExpression, UnaryDataRange,
};
use tokio::io::AsyncRead;

use super::{
    DocumentEvent, FrameSubject, Kind, ManchesterReader, ReadError, Stage, Token,
    operand::{AnnotatedClass, CapturedOperand},
    resolve_document_name, unannotated_list_operand,
};
use crate::{Name, ParseError, parse_data_range_tokens};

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

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    pub(super) async fn property_description(
        &mut self,
        clause: PropertyDescriptionClause,
        subject: FrameSubject,
    ) -> Result<(Axiom, Option<Token>), ReadError> {
        use PropertyDescriptionClause::*;
        let (keyword, frame) = match clause {
            ObjectDomain => ("Domain:", EntityKind::ObjectProperty),
            ObjectRange => ("Range:", EntityKind::ObjectProperty),
            DataDomain => ("Domain:", EntityKind::DataProperty),
            DataRange => {
                let (annotations, range, offset, boundary) = self
                    .data_range_operand("Range:", EntityKind::DataProperty)
                    .await?;
                let range =
                    UnaryDataRange::try_new(range).map_err(|error| ReadError::DataRange {
                        offset,
                        error: ParseError::Structure(error),
                    })?;
                let axiom = Axiom::data_property_range(subject.into_iri(), range);
                return Ok((axiom.with_annotations(annotations), boundary));
            }
        };
        let AnnotatedClass {
            annotations,
            class: description,
            boundary,
        } = self.class_operand(keyword, Some(frame)).await?;
        let axiom = match clause {
            ObjectDomain => {
                Axiom::object_property_domain(subject.into_object_property(), description)
            }
            ObjectRange => {
                Axiom::object_property_range(subject.into_object_property(), description)
            }
            DataDomain => Axiom::data_property_domain(subject.into_iri(), description),
            DataRange => unreachable!("data property ranges use the data range grammar"),
        };
        Ok((axiom.with_annotations(annotations), boundary))
    }

    pub(super) async fn property_relation(
        &mut self,
        relation: PropertyRelation,
        entity: FrameSubject,
    ) -> Result<Axiom, ReadError> {
        let (annotations, token) = self.annotated_token("property operand").await?;
        Ok(self
            .unannotated_property_relation(relation, entity, token)
            .await?
            .with_annotations(annotations))
    }

    async fn unannotated_property_relation(
        &mut self,
        relation: PropertyRelation,
        entity: FrameSubject,
        token: Token,
    ) -> Result<Axiom, ReadError> {
        use PropertyRelation::*;
        if entity.kind() == EntityKind::DataProperty {
            if matches!(&token.kind, Kind::Word(word) if word == "inverse") {
                return Err(ReadError::Syntax {
                    expected: "named data property",
                    offset: token.offset,
                });
            }
            let subject = entity.into_iri();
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
        let subject = entity.into_object_property();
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
        entity: FrameSubject,
    ) -> Result<(Axiom, Option<Token>), ReadError> {
        let (annotations, token) = self.annotated_token("property characteristic").await?;
        let (axiom, boundary) = self.characteristic(entity, token).await?;
        Ok((axiom.with_annotations(annotations), boundary))
    }

    async fn characteristic(
        &mut self,
        entity: FrameSubject,
        token: Token,
    ) -> Result<(Axiom, Option<Token>), ReadError> {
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
            return Ok((Axiom::functional_data_property(entity.into_iri()), boundary));
        }
        let property = entity.into_object_property();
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
        property: ObjectPropertyExpression,
        offset: usize,
    ) -> Result<DocumentEvent, ReadError> {
        let limit = self.axiom_operand_limit.get();
        let mut members = Vec::new();
        let mut axiom_annotations = AxiomAnnotations::empty();
        loop {
            if members.len() == limit {
                return Err(ReadError::AxiomOperandLimit { limit, offset });
            }
            let start = self.lexer.start_item();
            let (annotations, token) = self.annotated_token("chain property").await?;
            if members.is_empty() {
                // Chain annotations precede the first member.
                axiom_annotations = annotations;
            } else {
                unannotated_list_operand(&annotations, start)?;
            }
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
            Axiom::sub_object_property_of(SubObjectPropertyExpression::Chain(chain), property)
                .with_annotations(axiom_annotations),
        )))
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
        if !matches!(&token.kind, Kind::Word(word) if word == "inverse") {
            let offset = token.offset;
            return Ok((self.resolve_iri(token)?, false, offset));
        }
        let expected = "inverse object property IRI";
        let mut token = self.required(expected).await?;
        // The OWL API writes the property in parentheses.
        let grouped = matches!(token.kind, Kind::OpenGroup);
        if grouped {
            token = self.required(expected).await?;
        }
        let offset = token.offset;
        let iri = self.resolve_iri(token)?;
        if grouped {
            self.lexer.close_group().await?;
        }
        Ok((iri, true, offset))
    }

    pub(super) async fn datatype_definition(
        &mut self,
        datatype: Iri<String>,
    ) -> Result<DocumentEvent, ReadError> {
        let kind = EntityKind::Datatype;
        let (annotations, range, _, boundary) =
            self.data_range_operand("EquivalentTo:", kind).await?;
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
        Ok(DocumentEvent::Axiom(Box::new(
            Axiom::datatype_definition(datatype, range).with_annotations(annotations),
        )))
    }

    async fn data_range_operand(
        &mut self,
        keyword: &'static str,
        frame: EntityKind,
    ) -> Result<(AxiomAnnotations, DataRange, usize, Option<Token>), ReadError> {
        if self.class_expressions.is_some() {
            let CapturedOperand {
                annotations,
                operand,
                limits,
            } = self.capture_expression_operand(Some(frame)).await?;
            let range = parse_data_range_tokens(
                &self.lexer.operand,
                operand.span,
                limits,
                |name, _| resolve_document_name(&self.prefixes, name),
                &mut self.event_budget,
            )
            .map_err(|error| {
                let error = error.with_full_name(|name| {
                    resolve_document_name(&self.prefixes, Name::Short(name))
                });
                ReadError::data_range(operand.offset, error)
            })?;
            self.report_facet_numbers(&operand);
            return Ok((annotations, range, operand.offset, operand.boundary));
        }

        let (annotations, token) = self.annotated_token("named datatype").await?;
        if matches!(&token.kind, Kind::OpenGroup | Kind::OpenEnumeration)
            || matches!(&token.kind, Kind::Word(word) if word == "not")
        {
            return Err(ReadError::Unsupported {
                keyword: keyword.to_owned(),
                offset: token.offset,
            });
        }
        let offset = token.offset;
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
        Ok((annotations, range, offset, boundary))
    }
}
