use std::{fmt, num::NonZeroUsize};

use iri_rfc3987::Iri;
use owl_structural_model::{
    Axiom, BuiltInEntity, Cardinality, ClassExpression, DataRange, Individual,
    ObjectPropertyExpression, OwlDatatype, OwlLiteral,
};

use rdf_structural_model::LiteralFacets;

use crate::{MAX_DEPTH, data_range::facet_spelling, valid_local_name};

/// Bounds for one rendered UTF-8 editor field.
#[derive(Clone, Copy, Debug)]
pub struct RenderLimits {
    pub output_bytes: NonZeroUsize,
    pub iri_bytes: NonZeroUsize,
    /// Maximum parser nesting in the emitted field. At most 32.
    pub depth: usize,
}

/// Failure to render a structural value within the supported syntax and limits.
#[derive(Debug, PartialEq, Eq)]
pub enum RenderError {
    OutputLimit { limit: usize },
    IriLimit { limit: usize },
    InvalidDepth,
    DepthLimit { limit: usize },
    BlankNodeScope,
    BlankNodeLabel,
    Unsupported,
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutputLimit { limit } => write!(f, "rendered expression exceeds {limit} bytes"),
            Self::IriLimit { limit } => write!(f, "IRI exceeds {limit} bytes"),
            Self::InvalidDepth => write!(f, "nesting limit must be at most {MAX_DEPTH}"),
            Self::DepthLimit { limit } => write!(f, "expression exceeds nesting limit {limit}"),
            Self::BlankNodeScope => f.write_str("anonymous individual requires its document scope"),
            Self::BlankNodeLabel => {
                f.write_str("anonymous individual label is not valid Manchester syntax")
            }
            Self::Unsupported => f.write_str("Manchester rendering is unsupported for this form"),
        }
    }
}

impl std::error::Error for RenderError {}

/// Render one class expression with full IRIs and grammar-required groups.
///
/// An anonymous individual requires the supplied document scope to match its
/// identity. Its label must be legal Manchester syntax. Operand occurrences
/// retain their stored order. No partial output is returned on error.
pub fn render_class_expression(
    expression: &ClassExpression,
    limits: RenderLimits,
    blank_scope: Option<&Iri<String>>,
) -> Result<String, RenderError> {
    let mut renderer = Renderer::new(limits, blank_scope)?;
    renderer.expression(expression, Context::Description, 0)?;
    Ok(renderer.output)
}

/// Render a named datatype or Boolean combination as one bounded editor field.
///
/// Full IRIs and grammar-required groups preserve datatype identity and
/// grouping. Literal enumerations and Manchester datatype facets are supported.
pub fn render_data_range(range: &DataRange, limits: RenderLimits) -> Result<String, RenderError> {
    let mut renderer = Renderer::new(limits, None)?;
    renderer.range(range, Context::Description, 0)?;
    Ok(renderer.output)
}

/// Render one unannotated property assertion as an individual frame.
///
/// The output is `Individual: <subject>` followed by one `Facts:` entry,
/// optionally negated. Named and scoped anonymous individuals are supported
/// as subject and object operands. Manchester facts take a named property,
/// so inverse object properties, annotated assertions and other axioms
/// return `RenderError::Unsupported`. No partial output is returned on error.
pub fn render_individual_fact(
    axiom: &Axiom,
    limits: RenderLimits,
    blank_scope: Option<&Iri<String>>,
) -> Result<String, RenderError> {
    if !axiom.annotations().is_empty() {
        return Err(RenderError::Unsupported);
    }
    let mut renderer = Renderer::new(limits, blank_scope)?;
    match axiom {
        Axiom::ObjectPropertyAssertion {
            property,
            source,
            target,
            ..
        } => renderer.object_fact(false, property, source, target)?,
        Axiom::NegativeObjectPropertyAssertion {
            property,
            source,
            target,
            ..
        } => renderer.object_fact(true, property, source, target)?,
        Axiom::DataPropertyAssertion {
            property,
            source,
            value,
            ..
        } => renderer.data_fact(false, property, source, value)?,
        Axiom::NegativeDataPropertyAssertion {
            property,
            source,
            value,
            ..
        } => renderer.data_fact(true, property, source, value)?,
        _ => return Err(RenderError::Unsupported),
    }
    Ok(renderer.output)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Context {
    Description,
    Conjunction,
    Primary,
    PositivePrimary,
}

pub(crate) struct Renderer<'a> {
    output: String,
    limits: RenderLimits,
    blank_scope: Option<&'a Iri<String>>,
}

impl<'a> Renderer<'a> {
    pub(crate) fn new(
        limits: RenderLimits,
        blank_scope: Option<&'a Iri<String>>,
    ) -> Result<Self, RenderError> {
        if limits.depth > MAX_DEPTH {
            return Err(RenderError::InvalidDepth);
        }
        Ok(Self {
            output: String::new(),
            limits,
            blank_scope,
        })
    }

    pub(crate) fn into_output(self) -> String {
        self.output
    }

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
            self.range(range, Context::Description, inner)?;
            return self.push(")");
        }
        match range {
            Datatype(iri) => self.iri(iri),
            DataIntersectionOf(operands) => {
                self.boolean(operands, " and ", Context::Primary, depth, Self::range)
            }
            DataUnionOf(operands) => {
                self.boolean(operands, " or ", Context::Conjunction, depth, Self::range)
            }
            DataComplementOf(operand) => {
                self.push("not ")?;
                self.range(operand, Context::PositivePrimary, self.descend(depth)?)
            }
            DataOneOf(values) => {
                self.push("{")?;
                for (index, value) in values.iter().enumerate() {
                    if index != 0 {
                        self.push(", ")?;
                    }
                    self.literal(value)?;
                }
                self.push("}")
            }
            DatatypeRestriction {
                datatype,
                restrictions,
            } => {
                self.iri(datatype)?;
                self.push("[")?;
                for (index, restriction) in restrictions.iter().enumerate() {
                    if index != 0 {
                        self.push(", ")?;
                    }
                    let spelling =
                        facet_spelling(restriction.facet()).ok_or(RenderError::Unsupported)?;
                    self.check_iri(restriction.facet())?;
                    self.push(spelling)?;
                    self.push(" ")?;
                    self.literal(restriction.value())?;
                }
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
            self.expression(expression, Context::Description, inner)?;
            return self.push(")");
        }
        match expression {
            Named(iri) => self.iri(iri),
            ObjectIntersectionOf(operands) => {
                self.boolean(operands, " and ", Context::Primary, depth, Self::expression)
            }
            ObjectUnionOf(operands) => self.boolean(
                operands,
                " or ",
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
                for (index, individual) in individuals.iter().enumerate() {
                    if index != 0 {
                        self.push(", ")?;
                    }
                    self.individual(individual)?;
                }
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

    fn boolean<T>(
        &mut self,
        operands: &[T],
        separator: &str,
        context: Context,
        depth: usize,
        render: fn(&mut Self, &T, Context, usize) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        for (index, operand) in operands.iter().enumerate() {
            if index != 0 {
                self.push(separator)?;
            }
            render(self, operand, context, depth)?;
        }
        Ok(())
    }

    fn filler(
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

    fn cardinality(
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

    fn data_quantifier(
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

    fn data_cardinality(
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

    fn fact_head(
        &mut self,
        negative: bool,
        subject: &Individual,
        property: &Iri<String>,
    ) -> Result<(), RenderError> {
        self.push("Individual: ")?;
        self.individual(subject)?;
        self.push("\n    Facts: ")?;
        if negative {
            self.push("not ")?;
        }
        self.iri(property)?;
        self.push(" ")
    }

    fn object_fact(
        &mut self,
        negative: bool,
        property: &ObjectPropertyExpression,
        subject: &Individual,
        object: &Individual,
    ) -> Result<(), RenderError> {
        let ObjectPropertyExpression::Named(property) = property else {
            return Err(RenderError::Unsupported);
        };
        self.fact_head(negative, subject, property)?;
        self.individual(object)
    }

    fn data_fact(
        &mut self,
        negative: bool,
        property: &Iri<String>,
        subject: &Individual,
        value: &OwlLiteral,
    ) -> Result<(), RenderError> {
        self.fact_head(negative, subject, property)?;
        self.literal(value)
    }

    pub(crate) fn literal(&mut self, value: &OwlLiteral) -> Result<(), RenderError> {
        let metadata = value.metadata();
        self.check_iri(metadata.datatype())?;
        self.push("\"")?;
        self.check_output(value.lexical().len())?;
        let mut start = 0;
        for (index, ch) in value.lexical().char_indices() {
            if matches!(ch, '\\' | '"') {
                self.push(&value.lexical()[start..index])?;
                self.push("\\")?;
                start = index;
            }
        }
        self.push(&value.lexical()[start..])?;
        self.push("\"")?;
        match metadata.facets() {
            LiteralFacets::None if metadata.datatype().as_str() == OwlDatatype::String.as_str() => {
                Ok(())
            }
            LiteralFacets::None => {
                self.push("^^")?;
                self.iri(metadata.datatype())
            }
            LiteralFacets::Language(tag) => {
                self.push("@")?;
                self.push(tag.as_str())
            }
            LiteralFacets::Directional { .. } => Err(RenderError::Unsupported),
        }
    }

    pub(crate) fn individual(&mut self, individual: &Individual) -> Result<(), RenderError> {
        match individual {
            Individual::Named(iri) => self.iri(iri),
            Individual::Anonymous(blank) => {
                if self.blank_scope != Some(blank.scope()) {
                    return Err(RenderError::BlankNodeScope);
                }
                self.check_iri(blank.scope())?;
                if !valid_local_name(blank.label()) {
                    return Err(RenderError::BlankNodeLabel);
                }
                self.push("_:")?;
                self.push(blank.label())
            }
        }
    }

    pub(crate) fn property(
        &mut self,
        property: &ObjectPropertyExpression,
    ) -> Result<(), RenderError> {
        match property {
            ObjectPropertyExpression::Named(iri) => self.iri(iri),
            ObjectPropertyExpression::InverseOf(iri) => {
                self.push("inverse ")?;
                self.iri(iri)
            }
        }
    }

    pub(crate) fn iri(&mut self, iri: &Iri<String>) -> Result<(), RenderError> {
        self.check_iri(iri)?;
        self.push("<")?;
        self.push(iri.as_str())?;
        self.push(">")
    }

    fn check_iri(&self, iri: &Iri<String>) -> Result<(), RenderError> {
        let limit = self.limits.iri_bytes.get();
        if iri.as_str().len() > limit {
            return Err(RenderError::IriLimit { limit });
        }
        Ok(())
    }

    fn descend(&self, depth: usize) -> Result<usize, RenderError> {
        let limit = self.limits.depth;
        if depth >= limit {
            return Err(RenderError::DepthLimit { limit });
        }
        Ok(depth + 1)
    }

    pub(crate) fn push(&mut self, value: &str) -> Result<(), RenderError> {
        self.check_output(value.len())?;
        self.output.push_str(value);
        Ok(())
    }

    fn check_output(&self, bytes: usize) -> Result<(), RenderError> {
        let limit = self.limits.output_bytes.get();
        if bytes > limit - self.output.len() {
            return Err(RenderError::OutputLimit { limit });
        }
        Ok(())
    }
}
