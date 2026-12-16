use owl_structural_model::{Annotation, AnnotationValue, AxiomAnnotations, Individual};

use crate::{RenderError, render::Renderer};

/// Nesting levels the reader accepts in one annotation tree.
const ANNOTATION_DEPTH: usize = 64;

impl Renderer<'_> {
    /// Write a leading `Annotations:` list followed by a space, or nothing
    /// for an empty list.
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
            AnnotationValue::Iri(iri) => self.iri(iri),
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
        if depth == ANNOTATION_DEPTH {
            return Err(RenderError::DepthLimit {
                limit: ANNOTATION_DEPTH,
            });
        }
        self.push("Annotations: ")?;
        for (index, annotation) in annotations.as_slice().iter().enumerate() {
            if index != 0 {
                self.push(", ")?;
            }
            self.annotation_at(annotation, depth + 1)?;
        }
        self.push(" ")
    }

    fn annotation_at(&mut self, annotation: &Annotation, depth: usize) -> Result<(), RenderError> {
        self.nested_annotations(annotation.annotations(), depth)?;
        self.iri(annotation.property())?;
        self.push(" ")?;
        self.annotation_value(annotation.value())
    }
}
