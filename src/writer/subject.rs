use iri_rfc3987::Iri;
use owl_structural_model::{
    AxiomAnnotations, BlankNodeId, ClassExpression, Entity, EntityKind, Individual,
    ObjectPropertyExpression,
};

use crate::{
    RenderError,
    render::{Context, Group, Renderer},
};

/// The subject of one Manchester frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum FrameSubject {
    Named(Entity),
    Anonymous(BlankNodeId),
    /// The header of a frame about a class expression, as it is written. Two
    /// headers are compared in linear time, and two large expressions are not.
    Expression(String),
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

    /// The subject of a frame about `class`, which `renderer` writes. It has to
    /// be empty, and is again.
    pub(super) fn expression(
        class: &ClassExpression,
        renderer: &mut Renderer<'_>,
    ) -> Result<Self, RenderError> {
        renderer.push("\nClass: ")?;
        renderer.start(Group::Header);
        renderer.expression(class, Context::Description, 0)?;
        renderer.end();
        renderer.push("\n")?;
        renderer.take().map(Self::Expression)
    }

    pub(super) fn has_iri(&self, iri: &Iri<String>) -> bool {
        matches!(self, Self::Named(entity) if entity.iri() == iri)
    }

    const fn keyword(kind: EntityKind) -> &'static str {
        match kind {
            EntityKind::Class => "Class:",
            EntityKind::Datatype => "Datatype:",
            EntityKind::ObjectProperty => "ObjectProperty:",
            EntityKind::DataProperty => "DataProperty:",
            EntityKind::AnnotationProperty => "AnnotationProperty:",
            EntityKind::NamedIndividual => "Individual:",
        }
    }

    /// Write the frame header on its own line after a blank line.
    pub(super) fn render_header(&self, renderer: &mut Renderer<'_>) -> Result<(), RenderError> {
        let start = |renderer: &mut Renderer<'_>, kind| {
            renderer.push("\n")?;
            renderer.push(Self::keyword(kind))?;
            renderer.push(" ")
        };
        match self {
            Self::Named(entity) => {
                start(renderer, entity.kind())?;
                renderer.iri(entity.iri())?;
            }
            Self::Anonymous(blank) => {
                start(renderer, EntityKind::NamedIndividual)?;
                renderer.individual(&Individual::Anonymous(blank.clone()))?;
            }
            Self::Expression(header) => return renderer.push(header),
        }
        renderer.push("\n")
    }

    /// Write the header of a frame for `entity` with the annotations of its
    /// declaration, a form of the OWL API. It reads a boolean there only
    /// without quotes.
    pub(super) fn render_declaration(
        entity: &Entity,
        annotations: &AxiomAnnotations,
        renderer: &mut Renderer<'_>,
    ) -> Result<(), RenderError> {
        renderer.push("\n")?;
        renderer.push(Self::keyword(entity.kind()))?;
        renderer.push(" ")?;
        renderer.start(Group::Header);
        renderer.with_bare_booleans(|renderer| renderer.leading_annotations(annotations))?;
        renderer.iri(entity.iri())?;
        renderer.end();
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
