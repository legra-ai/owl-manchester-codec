use iri_rfc3987::Iri;
use owl_structural_model::{
    BuiltInEntity, ClassExpression, ObjectPropertyExpression, OperandList, UnaryDataRange,
};

use super::head::{Flat, Head};
use super::{Kind, Parser, PrimaryForm, Restriction, Token};
use crate::{Name, NameRole, ParseError};

impl<'a, F: FnMut(Name<'_>, NameRole) -> Option<Iri<String>>> Parser<'a, F> {
    /// The name that is the whole expression, as in most axioms. Its class
    /// needs none of the steps for an expression.
    pub(crate) fn only_name(&self) -> Option<Token<'a>> {
        if self.tokens.len() != 1 {
            return None;
        }
        let token = self.peek();
        let starts_more = matches!(token.kind, Kind::Word("not" | "inverse"));
        (token.kind.is_name() && !starts_more).then_some(token)
    }

    /// The class `name`, which is the whole expression. Counts and fails like
    /// [`Self::disjunction`].
    pub(crate) fn named_class(&mut self, name: Token<'a>) -> Result<ClassExpression, ParseError> {
        self.charge(0, name.offset)?;
        self.resolve(name, NameRole::Class)
            .map(ClassExpression::named)
    }

    // A level of nesting goes through `disjunction`, `conjunction`, `primary`
    // and `atom`. They leave what does not nest to others, so that a level
    // takes little stack.

    pub(crate) fn disjunction(&mut self, depth: usize) -> Result<ClassExpression, ParseError> {
        let first = self.conjunction(depth)?;
        if !self.word("or") {
            return Ok(first);
        }
        self.disjuncts(first, depth)
    }

    /// The operands after `first or`.
    fn disjuncts(
        &mut self,
        first: ClassExpression,
        depth: usize,
    ) -> Result<ClassExpression, ParseError> {
        let mut operands = vec![first];
        loop {
            operands.push(self.conjunction(depth)?);
            if !self.word("or") {
                return ClassExpression::object_union_of(operands).map_err(ParseError::Structure);
            }
        }
    }

    pub(crate) fn conjunction(&mut self, depth: usize) -> Result<ClassExpression, ParseError> {
        if let Some(class) = self.before_that() {
            return self.restricted(class, depth);
        }
        let first = self.primary(depth, PrimaryForm::Any)?;
        if !self.word("and") {
            return Ok(first);
        }
        self.conjuncts(first, depth, PrimaryForm::Any)
    }

    /// The name before `that`, if both are next.
    fn before_that(&mut self) -> Option<Token<'a>> {
        let start = self.cursor;
        let head = self.take();
        if head.kind.is_name() && self.word("that") {
            return Some(head);
        }
        self.cursor = start;
        None
    }

    /// A named class with the restrictions after `that`.
    fn restricted(
        &mut self,
        class: Token<'a>,
        depth: usize,
    ) -> Result<ClassExpression, ParseError> {
        let class = ClassExpression::named(self.resolve(class, NameRole::Class)?);
        self.conjuncts(class, depth, PrimaryForm::Restriction)
    }

    /// The operands after `first and`, or after `first that`.
    fn conjuncts(
        &mut self,
        first: ClassExpression,
        depth: usize,
        form: PrimaryForm,
    ) -> Result<ClassExpression, ParseError> {
        let mut operands = vec![first];
        loop {
            operands.push(self.primary(depth, form)?);
            if !self.word("and") {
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
        let start = self.peek().offset;
        self.charge(0, start)?;
        if self.word("not") {
            return self
                .atom(self.descend(depth, start)?, form)
                .map(ClassExpression::object_complement_of);
        }
        self.atom(depth, form)
    }

    fn atom(&mut self, depth: usize, form: PrimaryForm) -> Result<ClassExpression, ParseError> {
        let first = self.take();
        if form == PrimaryForm::Any && matches!(first.kind, Kind::Open) {
            let inner = self.descend(depth, first.offset)?;
            let expression = self.disjunction(inner);
            if expression.is_ok() {
                self.close()?;
            }
            return expression;
        }
        self.ungrouped(first, depth, form)
    }

    /// The expression that starts with `first`, which opens no group.
    fn ungrouped(
        &mut self,
        first: Token<'a>,
        depth: usize,
        form: PrimaryForm,
    ) -> Result<ClassExpression, ParseError> {
        match self.flat(first, depth, form)? {
            Flat::Complete(expression) => Ok(expression),
            Flat::Open(head, depth) => self
                .primary(depth, PrimaryForm::Any)
                .map(|filler| head.with_filler(filler)),
        }
    }

    /// The expression that starts with `first`, up to its class filler.
    fn flat(
        &mut self,
        first: Token<'a>,
        depth: usize,
        form: PrimaryForm,
    ) -> Result<Flat, ParseError> {
        match first.kind {
            Kind::OpenEnumeration if form == PrimaryForm::Any => {
                self.enumeration().map(Flat::Complete)
            }
            Kind::Word("inverse") => {
                let property = self.inverse_operand()?;
                self.restriction(property, depth, true, PrimaryForm::Restriction)
            }
            kind if kind.is_name() => self.restriction(first, depth, false, form),
            _ => Err(ParseError::Syntax {
                expected: match form {
                    PrimaryForm::Any => "class or restriction",
                    PrimaryForm::Restriction => "restriction",
                },
                offset: first.offset,
            }),
        }
    }

    /// The property after `inverse`. The OWL API writes it in parentheses.
    fn inverse_operand(&mut self) -> Result<Token<'a>, ParseError> {
        let property = self.take();
        if !matches!(property.kind, Kind::Open) {
            return Ok(property);
        }
        let property = self.take();
        self.close()?;
        Ok(property)
    }

    /// The parenthesis that ends a group.
    pub(crate) fn close(&mut self) -> Result<(), ParseError> {
        let close = self.take();
        if matches!(close.kind, Kind::Close) {
            return Ok(());
        }
        Err(ParseError::Syntax {
            expected: "closing parenthesis",
            offset: close.offset,
        })
    }

    fn restriction(
        &mut self,
        property: Token<'a>,
        depth: usize,
        inverse: bool,
        form: PrimaryForm,
    ) -> Result<Flat, ParseError> {
        let operator = self.peek();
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
                let class = self.resolve(property, NameRole::Class)?;
                return Ok(Flat::Complete(ClassExpression::named(class)));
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
            (None, Some(iri)) => self
                .data_restriction(restriction, iri, depth, operator.offset)
                .map(Flat::Complete),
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

    fn object_restriction(
        &mut self,
        restriction: Restriction,
        property: ObjectPropertyExpression,
        depth: usize,
        offset: usize,
    ) -> Result<Flat, ParseError> {
        let (head, depth) = match restriction {
            Restriction::Some => (Head::Some(property), Some(self.descend(depth, offset)?)),
            Restriction::Only => (Head::Only(property), Some(self.descend(depth, offset)?)),
            Restriction::Min | Restriction::Max | Restriction::Exactly => {
                let cardinality = self.cardinality()?;
                let head = match restriction {
                    Restriction::Min => Head::Min(cardinality, property),
                    Restriction::Max => Head::Max(cardinality, property),
                    _ => Head::Exactly(cardinality, property),
                };
                (head, self.cardinality_filler_depth(depth)?)
            }
            Restriction::HasSelf => {
                return Ok(Flat::Complete(ClassExpression::object_has_self(property)));
            }
            Restriction::HasValue => {
                let value = ClassExpression::object_has_value(property, self.individual()?);
                return Ok(Flat::Complete(value));
            }
        };
        Ok(match depth {
            Some(depth) => Flat::Open(head, depth),
            None => Flat::Complete(head.with_filler(ClassExpression::thing())),
        })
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
        let next = self.peek();
        match next.kind {
            Kind::End | Kind::Close | Kind::Word("and" | "or") => Ok(None),
            _ => self.descend(depth, next.offset).map(Some),
        }
    }
}
