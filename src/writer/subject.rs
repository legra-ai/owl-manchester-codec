use iri_rfc3987::Iri;
use owl_structural_model::{
    BlankNodeId, ClassExpression, Entity, EntityKind, Individual, ObjectPropertyExpression,
};

use crate::{RenderError, render::Renderer};

/// The subject of one Manchester frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum FrameSubject {
    Named(Entity),
    Anonymous(BlankNodeId),
}

impl FrameSubject {
    pub(super) fn new(kind: EntityKind, iri: &Iri<String>) -> Self {
        Self::Named(Entity::new(kind, iri.clone()))
    }

    pub(super) fn individual(individual: &Individual) -> Self {
        match individual {
            Individual::Named(iri) => Self::new(EntityKind::NamedIndividual, iri),
            Individual::Anonymous(blank) => Self::Anonymous(blank.clone()),
        }
    }

    pub(super) fn has_iri(&self, iri: &Iri<String>) -> bool {
        matches!(self, Self::Named(entity) if entity.iri() == iri)
    }

    fn keyword(&self) -> &'static str {
        match self {
            Self::Named(entity) => match entity.kind() {
                EntityKind::Class => "Class:",
                EntityKind::Datatype => "Datatype:",
                EntityKind::ObjectProperty => "ObjectProperty:",
                EntityKind::DataProperty => "DataProperty:",
                EntityKind::AnnotationProperty => "AnnotationProperty:",
                EntityKind::NamedIndividual => "Individual:",
            },
            Self::Anonymous(_) => "Individual:",
        }
    }

    /// Write the frame header on its own line after a blank line.
    pub(super) fn render_header(&self, renderer: &mut Renderer<'_>) -> Result<(), RenderError> {
        renderer.push("\n")?;
        renderer.push(self.keyword())?;
        renderer.push(" ")?;
        match self {
            Self::Named(entity) => renderer.iri(entity.iri())?,
            Self::Anonymous(blank) => renderer.individual(&Individual::Anonymous(blank.clone()))?,
        }
        renderer.push("\n")
    }

    /// Split a two-operand list into the open frame and the other operand when
    /// one operand is the open frame's subject.
    pub(super) fn open_pair<'a, T>(
        operands: &'a [T],
        open: Option<&FrameSubject>,
        subject: impl Fn(&T) -> Option<FrameSubject>,
    ) -> Option<(FrameSubject, &'a T)> {
        let open = open?;
        let [first, second] = operands else {
            return None;
        };
        if subject(first).as_ref() == Some(open) {
            Some((open.clone(), second))
        } else if subject(second).as_ref() == Some(open) {
            Some((open.clone(), first))
        } else {
            None
        }
    }

    pub(super) fn class(class: &ClassExpression) -> Option<Self> {
        match class {
            ClassExpression::Named(iri) => Some(FrameSubject::new(EntityKind::Class, iri)),
            _ => None,
        }
    }

    pub(super) fn object_property(property: &ObjectPropertyExpression) -> Option<Self> {
        match property {
            ObjectPropertyExpression::Named(iri) => {
                Some(FrameSubject::new(EntityKind::ObjectProperty, iri))
            }
            ObjectPropertyExpression::InverseOf(_) => None,
        }
    }
}
