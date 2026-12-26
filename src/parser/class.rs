use iri_rfc3987::Iri;
use owl_structural_model::{
    BuiltInEntity, ClassExpression, ObjectPropertyExpression, OperandList, UnaryDataRange,
};

use super::{Kind, Parser, PrimaryForm, Restriction, Token};
use crate::{Name, NameRole, ParseError};

impl<'a, F: FnMut(Name<'_>, NameRole) -> Option<Iri<String>>> Parser<'a, F> {
    pub(crate) fn disjunction(&mut self, depth: usize) -> Result<ClassExpression, ParseError> {
        let first = self.conjunction(depth)?;
        if !self.word("or")? {
            return Ok(first);
        }
        let mut operands = vec![first];
        loop {
            operands.push(self.conjunction(depth)?);
            if !self.word("or")? {
                return ClassExpression::object_union_of(operands).map_err(ParseError::Structure);
            }
        }
    }

    pub(crate) fn conjunction(&mut self, depth: usize) -> Result<ClassExpression, ParseError> {
        let start = self.cursor;
        let head = self.take()?;
        let that = head.kind.is_name() && self.word("that")?;
        let (first, form) = if that {
            let class = self.resolve(head, NameRole::Class)?;
            (ClassExpression::named(class), PrimaryForm::Restriction)
        } else {
            self.cursor = start;
            let primary = self.primary(depth, PrimaryForm::Any)?;
            if !self.word("and")? {
                return Ok(primary);
            }
            (primary, PrimaryForm::Any)
        };
        let mut operands = vec![first];
        loop {
            operands.push(self.primary(depth, form)?);
            if !self.word("and")? {
                return ClassExpression::object_intersection_of(operands)
                    .map_err(ParseError::Structure);
            }
        }
    }

    pub(crate) fn primary(
        &mut self,
        depth: usize,
        form: PrimaryForm,
    ) -> Result<ClassExpression, ParseError> {
        let start = self.peek()?.offset;
        self.charge(0, start)?;
        let negated = self.word("not")?;
        let depth = if negated {
            self.descend(depth, start)?
        } else {
            depth
        };
        let first = self.take()?;
        let expression = match first.kind {
            Kind::Open if form == PrimaryForm::Any => {
                let expression = self.disjunction(self.descend(depth, first.offset)?)?;
                self.close()?;
                expression
            }
            Kind::OpenEnumeration if form == PrimaryForm::Any => self.enumeration()?,
            Kind::Word("inverse") => {
                let property = self.inverse_operand()?;
                self.restriction(property, depth, true, PrimaryForm::Restriction)?
            }
            kind if kind.is_name() => self.restriction(first, depth, false, form)?,
            _ => {
                return Err(ParseError::Syntax {
                    expected: match form {
                        PrimaryForm::Any => "class or restriction",
                        PrimaryForm::Restriction => "restriction",
                    },
                    offset: first.offset,
                });
            }
        };
        Ok(if negated {
            ClassExpression::object_complement_of(expression)
        } else {
            expression
        })
    }

    /// The property after `inverse`. The OWL API writes it in parentheses.
    fn inverse_operand(&mut self) -> Result<Token<'a>, ParseError> {
        let property = self.take()?;
        if !matches!(property.kind, Kind::Open) {
            return Ok(property);
        }
        let property = self.take()?;
        self.close()?;
        Ok(property)
    }

    /// The parenthesis that ends a group.
    fn close(&mut self) -> Result<(), ParseError> {
        let close = self.take()?;
        if matches!(close.kind, Kind::Close) {
            return Ok(());
        }
        Err(ParseError::Syntax {
            expected: "closing parenthesis",
            offset: close.offset,
        })
    }

    pub(crate) fn restriction(
        &mut self,
        property: Token<'a>,
        depth: usize,
        inverse: bool,
        form: PrimaryForm,
    ) -> Result<ClassExpression, ParseError> {
        let operator = self.peek()?;
        let restriction = match operator.kind {
            Kind::Word("some") => Restriction::Some,
            Kind::Word("only") => Restriction::Only,
            Kind::Word("min") => Restriction::Min,
            Kind::Word("max") => Restriction::Max,
            Kind::Word("exactly") => Restriction::Exactly,
            Kind::Word("Self") => Restriction::HasSelf,
            Kind::Word("value") => Restriction::HasValue,
            Kind::Word("that") => {
                return Err(ParseError::Unsupported {
                    offset: operator.offset,
                });
            }
            _ if form == PrimaryForm::Any => {
                return Ok(ClassExpression::named(
                    self.resolve(property, NameRole::Class)?,
                ));
            }
            _ => {
                return Err(ParseError::Syntax {
                    expected: "restriction operator",
                    offset: operator.offset,
                });
            }
        };
        self.cursor = operator.next;
        if inverse || matches!(restriction, Restriction::HasSelf) {
            let iri = self.resolve(property, NameRole::ObjectProperty)?;
            let property = if inverse {
                ObjectPropertyExpression::inverse_of(iri)
            } else {
                ObjectPropertyExpression::named(iri)
            };
            return self.object_restriction(restriction, property, depth, operator.offset);
        }

        let object = self.property_role(property, NameRole::ObjectProperty)?;
        let data = self.property_role(property, NameRole::DataProperty)?;
        match (object, data) {
            (Some(iri), None) => self.object_restriction(
                restriction,
                ObjectPropertyExpression::named(iri),
                depth,
                operator.offset,
            ),
            (None, Some(iri)) => self.data_restriction(restriction, iri, depth, operator.offset),
            (Some(_), Some(_)) => Err(ParseError::AmbiguousProperty {
                offset: property.offset,
            }),
            (None, None) => Err(ParseError::UnresolvedProperty {
                offset: property.offset,
            }),
        }
    }

    pub(crate) fn property_role(
        &mut self,
        property: Token<'a>,
        role: NameRole,
    ) -> Result<Option<Iri<String>>, ParseError> {
        match self.resolve(property, role) {
            Ok(iri) => Ok(Some(iri)),
            Err(ParseError::Unresolved { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn object_restriction(
        &mut self,
        restriction: Restriction,
        property: ObjectPropertyExpression,
        depth: usize,
        offset: usize,
    ) -> Result<ClassExpression, ParseError> {
        use ClassExpression as Expr;
        match restriction {
            Restriction::Some | Restriction::Only => {
                let filler = self.primary(self.descend(depth, offset)?, PrimaryForm::Any)?;
                Ok(match restriction {
                    Restriction::Some => Expr::object_some_values_from(property, filler),
                    _ => Expr::object_all_values_from(property, filler),
                })
            }
            Restriction::Min | Restriction::Max | Restriction::Exactly => {
                let cardinality = self.cardinality()?;
                let filler = self
                    .cardinality_filler_depth(depth)?
                    .map(|inner| self.primary(inner, PrimaryForm::Any))
                    .transpose()?;
                Ok(match restriction {
                    Restriction::Min => Expr::object_min_cardinality(cardinality, property, filler),
                    Restriction::Max => Expr::object_max_cardinality(cardinality, property, filler),
                    _ => Expr::object_exact_cardinality(cardinality, property, filler),
                })
            }
            Restriction::HasSelf => Ok(Expr::object_has_self(property)),
            Restriction::HasValue => Ok(Expr::object_has_value(property, self.individual()?)),
        }
    }

    pub(crate) fn data_restriction(
        &mut self,
        restriction: Restriction,
        property: Iri<String>,
        depth: usize,
        offset: usize,
    ) -> Result<ClassExpression, ParseError> {
        use ClassExpression as Expr;
        match restriction {
            Restriction::Some | Restriction::Only => {
                let range = self.data_primary(self.descend(depth, offset)?)?;
                let properties =
                    OperandList::try_new(vec![property]).map_err(ParseError::Structure)?;
                Ok(match restriction {
                    Restriction::Some => Expr::DataSomeValuesFrom { properties, range },
                    _ => Expr::DataAllValuesFrom { properties, range },
                })
            }
            Restriction::Min | Restriction::Max | Restriction::Exactly => {
                let cardinality = self.cardinality()?;
                let range = if let Some(inner) = self.cardinality_filler_depth(depth)? {
                    UnaryDataRange::try_new(self.data_primary(inner)?)
                        .map_err(ParseError::Structure)?
                } else {
                    UnaryDataRange::datatype(
                        Iri::parse(BuiltInEntity::Literal.as_str())
                            .expect("built-in rdfs:Literal IRI is valid")
                            .into(),
                    )
                };
                Ok(match restriction {
                    Restriction::Min => Expr::DataMinCardinality {
                        cardinality,
                        property,
                        range,
                    },
                    Restriction::Max => Expr::DataMaxCardinality {
                        cardinality,
                        property,
                        range,
                    },
                    _ => Expr::DataExactCardinality {
                        cardinality,
                        property,
                        range,
                    },
                })
            }
            Restriction::HasValue => Ok(Expr::DataHasValue {
                property,
                value: self.literal()?,
            }),
            Restriction::HasSelf => Err(ParseError::Syntax {
                expected: "data property restriction operator",
                offset,
            }),
        }
    }

    pub(crate) fn cardinality_filler_depth(
        &self,
        depth: usize,
    ) -> Result<Option<usize>, ParseError> {
        let next = self.peek()?;
        match next.kind {
            Kind::End | Kind::Close | Kind::Word("and" | "or") => Ok(None),
            _ => self.descend(depth, next.offset).map(Some),
        }
    }
}
