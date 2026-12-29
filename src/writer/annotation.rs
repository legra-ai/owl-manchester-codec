use owl_structural_model::{Annotation, AnnotationValue, AxiomAnnotations, Individual};

use crate::{
    RenderError,
    render::{Group, Renderer},
};

impl Renderer<'_> {
    /// Write a leading `Annotations:` list followed by a space, or nothing
    /// for an empty list. What follows is another part of the group.
    pub(super) fn leading_annotations(
        &mut self,
        annotations: &AxiomAnnotations,
    ) -> Result<(), RenderError> {
        self.nested_annotations(annotations, 1)
    }

    /// Write one annotation with its nested annotations.
    pub(super) fn annotation(&mut self, annotation: &Annotation) -> Result<(), RenderError> {
        self.annotation_at(annotation, 1)
    }

    pub(super) fn annotation_value(&mut self, value: &AnnotationValue) -> Result<(), RenderError> {
        match value {
            // The OWL API refuses a prefixed name here if the document has no
            // frame for it.
            AnnotationValue::Iri(iri) => self.full_iri(iri),
            AnnotationValue::Literal(literal) => self.literal(literal),
            AnnotationValue::AnonymousIndividual(blank) => {
                self.individual(&Individual::Anonymous(blank.clone()))
            }
        }
    }

    fn nested_annotations(
        &mut self,
        annotations: &AxiomAnnotations,
        depth: usize,
    ) -> Result<(), RenderError> {
        if annotations.is_empty() {
            return Ok(());
        }
        let limit = self.annotation_depth();
        if depth == limit {
            return Err(RenderError::DepthLimit { limit });
        }
        self.push("Annotations: ")?;
        self.start(Group::Body);
        for (index, annotation) in annotations.as_slice().iter().enumerate() {
            if index != 0 {
                self.push(", ")?;
                self.part();
            }
            self.annotation_at(annotation, depth + 1)?;
        }
        self.end();
        self.push(" ")?;
        self.part();
        Ok(())
    }

    fn annotation_at(&mut self, annotation: &Annotation, depth: usize) -> Result<(), RenderError> {
        self.start(Group::Flat);
        self.nested_annotations(annotation.annotations(), depth)?;
        self.iri(annotation.property())?;
        self.push(" ")?;
        self.annotation_value(annotation.value())?;
        self.end();
        Ok(())
    }
}
