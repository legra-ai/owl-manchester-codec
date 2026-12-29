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
            _ => Context::PositivePrimary,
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
            DataUnionOf(operands) => {
                self.boolean(operands, "or ", Context::Conjunction, depth, Self::range)
            }
            DataComplementOf(operand) => {
                self.push("not ")?;
                self.range(operand, Context::PositivePrimary, self.descend(depth)?)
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
        let precedence = match expression {
            ObjectUnionOf(_) => Context::Description,
            ObjectIntersectionOf(_) => Context::Conjunction,
            ObjectComplementOf(_) => Context::Primary,
            _ => Context::PositivePrimary,
        };
        if precedence < context {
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
                self.expression(operand, Context::PositivePrimary, self.descend(depth)?)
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
        self.expression(filler, Context::Primary, self.descend(depth)?)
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
        self.expression(filler, Context::Primary, self.descend(depth)?)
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
