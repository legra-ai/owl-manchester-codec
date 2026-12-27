use iri_rfc3987::Iri;
use owl_structural_model::{
    AxiomAnnotations, ClassExpression, Individual, ObjectPropertyExpression,
};

use crate::{
    RenderError,
    render::{Group, Renderer},
};

/// One standalone axiom outside a frame.
///
/// Writing one closes the open frame, as the reader requires.
pub(super) enum Miscellaneous<'a> {
    EquivalentClasses(&'a [ClassExpression]),
    DisjointClasses(&'a [ClassExpression]),
    EquivalentObjectProperties(&'a [ObjectPropertyExpression]),
    DisjointObjectProperties(&'a [ObjectPropertyExpression]),
    EquivalentDataProperties(&'a [Iri<String>]),
    DisjointDataProperties(&'a [Iri<String>]),
    SameIndividual(&'a [Individual]),
    DifferentIndividuals(&'a [Individual]),
}

impl Miscellaneous<'_> {
    fn keyword(&self) -> &'static str {
        match self {
            Self::EquivalentClasses(_) => "EquivalentClasses:",
            Self::DisjointClasses(_) => "DisjointClasses:",
            Self::EquivalentObjectProperties(_) | Self::EquivalentDataProperties(_) => {
                "EquivalentProperties:"
            }
            Self::DisjointObjectProperties(_) | Self::DisjointDataProperties(_) => {
                "DisjointProperties:"
            }
            Self::SameIndividual(_) => "SameIndividual:",
            Self::DifferentIndividuals(_) => "DifferentIndividuals:",
        }
    }

    /// Write the axiom after a blank line. Its annotations precede the
    /// first operand.
    pub(super) fn render(
        &self,
        renderer: &mut Renderer<'_>,
        annotations: &AxiomAnnotations,
    ) -> Result<(), RenderError> {
        renderer.push("\n")?;
        renderer.push(self.keyword())?;
        renderer.push(" ")?;
        renderer.start(Group::Body);
        renderer.leading_annotations(annotations)?;
        match self {
            Self::EquivalentClasses(classes) | Self::DisjointClasses(classes) => {
                renderer.class_list(classes)?;
            }
            Self::EquivalentObjectProperties(properties)
            | Self::DisjointObjectProperties(properties) => {
                renderer.separated(properties, ", ", "", Renderer::property)?;
            }
            Self::EquivalentDataProperties(properties)
            | Self::DisjointDataProperties(properties) => {
                renderer.separated(properties, ", ", "", Renderer::iri)?;
            }
            Self::SameIndividual(individuals) | Self::DifferentIndividuals(individuals) => {
                renderer.separated(individuals, ", ", "", Renderer::individual)?;
            }
        }
        renderer.end();
        renderer.push("\n")
    }
}
