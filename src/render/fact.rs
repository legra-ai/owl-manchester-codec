use iri_rfc3987::Iri;
use owl_structural_model::{Individual, ObjectPropertyExpression, OwlLiteral};

use super::{RenderError, Renderer};

impl<'a> Renderer<'a> {
    pub(super) fn fact_head(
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

    pub(super) fn object_fact(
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

    pub(super) fn data_fact(
        &mut self,
        negative: bool,
        property: &Iri<String>,
        subject: &Individual,
        value: &OwlLiteral,
    ) -> Result<(), RenderError> {
        self.fact_head(negative, subject, property)?;
        self.literal(value)
    }
}
