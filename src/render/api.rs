use iri_rfc3987::Iri;
use owl_structural_model::{Axiom, ClassExpression, DataRange};

use super::{Context, RenderError, RenderLimits, Renderer};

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
