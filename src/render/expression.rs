use iri_rfc3987::Iri;
use owl_structural_model::{
    BuiltInEntity, Cardinality, ClassExpression, DataRange, ObjectPropertyExpression,
};

use super::{Context, Group, RenderError, Renderer};
use crate::data_range::facet_spelling;

impl<'a> Renderer<'a> {
    pub(crate) fn range(
        &mut self,
        range: &DataRange,
        context: Context,
        depth: usize,
    ) -> Result<(), RenderError> {
        use DataRange::*;
        let precedence = match range {
            DataUnionOf(_) => Context::Description,
            DataIntersectionOf(_) => Context::Conjunction,
            DataComplementOf(_) => Context::Primary,
            _ => Context::Alone,
        };
        if precedence < context {
            let inner = self.descend(depth)?;
            self.push("(")?;
            self.start(Group::Bracket);
            self.range(range, Context::Description, inner)?;
            self.end();
            return self.push(")");
        }
        match range {
            Datatype(iri) => self.iri(iri),
            // Manchester syntax has single-property data restrictions only,
            // so it cannot place a datatype of arity two or more.
            NaryDatatype { .. } => Err(RenderError::Unsupported),
            DataIntersectionOf(operands) => {
                self.boolean(operands, "and ", Context::Primary, depth, Self::range)
            }
            // The grammar needs no brackets around `and` within `or`. In a data
            // range the OWL API takes `or` first, and gives no error.
            DataUnionOf(operands) => {
                self.boolean(operands, "or ", Context::Primary, depth, Self::range)
            }
            DataComplementOf(operand) => {
                self.push("not ")?;
                self.range(operand, Context::Alone, self.descend(depth)?)
            }
            DataOneOf(values) => {
                self.push("{")?;
                self.start(Group::Bracket);
                for (index, value) in values.iter().enumerate() {
                    if index != 0 {
                        self.push(", ")?;
                        self.part();
                    }
                    self.literal(value)?;
                }
                self.end();
                self.push("}")
            }
            DatatypeRestriction {
                datatype,
                restrictions,
            } => {
                self.iri(datatype)?;
                self.push("[")?;
                self.start(Group::Bracket);
                for (index, restriction) in restrictions.iter().enumerate() {
                    if index != 0 {
                        self.push(", ")?;
                        self.part();
                    }
                    let spelling =
                        facet_spelling(restriction.facet()).ok_or(RenderError::Unsupported)?;
                    self.check_iri(restriction.facet())?;
                    self.push(spelling)?;
                    self.push(" ")?;
                    self.facet_value(restriction.value(), datatype)?;
                }
                self.end();
                self.push("]")
            }
        }
    }

    pub(crate) fn expression(
        &mut self,
        expression: &ClassExpression,
        context: Context,
        depth: usize,
    ) -> Result<(), RenderError> {
        use ClassExpression::*;
        if needs_brackets(expression, context) {
            let inner = self.descend(depth)?;
            self.push("(")?;
            self.start(Group::Bracket);
            self.expression(expression, Context::Description, inner)?;
            self.end();
            return self.push(")");
        }
        match expression {
            Named(iri) => self.iri(iri),
            ObjectIntersectionOf(operands) => {
                self.boolean(operands, "and ", Context::Primary, depth, Self::expression)
            }
            ObjectUnionOf(operands) => self.boolean(
                operands,
                "or ",
                Context::Conjunction,
                depth,
                Self::expression,
            ),
            ObjectComplementOf(operand) => {
                self.push("not ")?;
                self.expression(operand, Context::Alone, self.descend(depth)?)
            }
            ObjectOneOf(individuals) => {
                self.push("{")?;
                self.start(Group::Bracket);
                for (index, individual) in individuals.iter().enumerate() {
                    if index != 0 {
                        self.push(", ")?;
                        self.part();
                    }
                    self.individual(individual)?;
                }
                self.end();
                self.push("}")
            }
            ObjectSomeValuesFrom { property, filler } => {
                self.filler(property, " some ", filler, depth)
            }
            ObjectAllValuesFrom { property, filler } => {
                self.filler(property, " only ", filler, depth)
            }
            ObjectHasValue {
                property,
                individual,
            } => {
                self.property(property)?;
                self.push(" value ")?;
                self.individual(individual)
            }
            ObjectHasSelf { property } => {
                self.property(property)?;
                self.push(" Self")
            }
            ObjectMinCardinality {
                cardinality,
                property,
                filler,
            } => self.cardinality(property, " min ", cardinality, filler, depth),
            ObjectMaxCardinality {
                cardinality,
                property,
                filler,
            } => self.cardinality(property, " max ", cardinality, filler, depth),
            ObjectExactCardinality {
                cardinality,
                property,
                filler,
            } => self.cardinality(property, " exactly ", cardinality, filler, depth),
            DataSomeValuesFrom { properties, range } => {
                self.data_quantifier(properties.as_slice(), " some ", range, depth)
            }
            DataAllValuesFrom { properties, range } => {
                self.data_quantifier(properties.as_slice(), " only ", range, depth)
            }
            DataHasValue { property, value } => {
                self.iri(property)?;
                self.push(" value ")?;
                self.literal(value)
            }
            DataMinCardinality {
                cardinality,
                property,
                range,
            } => self.data_cardinality(property, " min ", cardinality, range, depth),
            DataMaxCardinality {
                cardinality,
                property,
                range,
            } => self.data_cardinality(property, " max ", cardinality, range, depth),
            DataExactCardinality {
                cardinality,
                property,
                range,
            } => self.data_cardinality(property, " exactly ", cardinality, range, depth),
        }
    }

    pub(super) fn boolean<T>(
        &mut self,
        operands: &[T],
        operator: &str,
        context: Context,
        depth: usize,
        render: fn(&mut Self, &T, Context, usize) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        // Without brackets, only `and` can be within this, which is `or` then.
        let has_groups = context == Context::Conjunction;
        for (index, operand) in operands.iter().enumerate() {
            if index != 0 {
                self.push(" ")?;
                self.part();
                self.push(operator)?;
            }
            if has_groups {
                self.start(Group::Hanging);
            }
            render(self, operand, context, depth)?;
            if has_groups {
                self.end();
            }
        }
        Ok(())
    }

    pub(super) fn filler(
        &mut self,
        property: &ObjectPropertyExpression,
        operator: &str,
        filler: &ClassExpression,
        depth: usize,
    ) -> Result<(), RenderError> {
        self.property(property)?;
        self.push(operator)?;
        self.expression(filler, Context::Alone, self.descend(depth)?)
    }

    pub(super) fn cardinality(
        &mut self,
        property: &ObjectPropertyExpression,
        operator: &str,
        cardinality: &Cardinality,
        filler: &ClassExpression,
        depth: usize,
    ) -> Result<(), RenderError> {
        self.property(property)?;
        self.push(operator)?;
        self.push(cardinality.as_str())?;
        if matches!(filler, ClassExpression::Named(iri) if iri.as_str() == BuiltInEntity::Thing.as_str())
        {
            return Ok(());
        }
        self.push(" ")?;
        self.expression(filler, Context::Alone, self.descend(depth)?)
    }

    pub(super) fn data_quantifier(
        &mut self,
        properties: &[Iri<String>],
        operator: &str,
        range: &DataRange,
        depth: usize,
    ) -> Result<(), RenderError> {
        let [property] = properties else {
            return Err(RenderError::Unsupported);
        };
        self.iri(property)?;
        self.push(operator)?;
        self.range(range, Context::Primary, self.descend(depth)?)
    }

    pub(super) fn data_cardinality(
        &mut self,
        property: &Iri<String>,
        operator: &str,
        cardinality: &Cardinality,
        range: &DataRange,
        depth: usize,
    ) -> Result<(), RenderError> {
        self.iri(property)?;
        self.push(operator)?;
        self.push(cardinality.as_str())?;
        if matches!(range, DataRange::Datatype(iri) if iri.as_str() == BuiltInEntity::Literal.as_str())
        {
            return Ok(());
        }
        self.push(" ")?;
        self.range(range, Context::Primary, self.descend(depth)?)
    }
}

/// Whether `expression` has brackets in this place.
///
/// The grammar needs them around `or` within `and`, and around both behind
/// `not` or as a filler. The OWL API also refuses these texts without them:
///
/// - behind `not` and as a filler, everything but a name or `{...}`:
///   `not (:p some :C)`, `:p only (not :C)`;
/// - in `and` and `or`, a restriction that ends in a data range, because the
///   operator behind it would go on with that range: `(:d some :T) and :C`. It
///   would read the last operand without them, but one that is last here can
///   have an operator of an outer `or` behind it.
const fn needs_brackets(expression: &ClassExpression, place: Context) -> bool {
    use ClassExpression::*;
    match (place, expression) {
        (Context::Description, _) | (_, Named(_) | ObjectOneOf(_)) => false,
        (Context::Alone, _)
        | (
            _,
            ObjectUnionOf(_)
            | DataSomeValuesFrom { .. }
            | DataAllValuesFrom { .. }
            | DataMinCardinality { .. }
            | DataMaxCardinality { .. }
            | DataExactCardinality { .. },
        ) => true,
        (_, ObjectIntersectionOf(_)) => matches!(place, Context::Primary),
        _ => false,
    }
}
