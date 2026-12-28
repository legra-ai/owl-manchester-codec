use iri_rfc3987::Iri;
use owl_structural_model::{Axiom, ClassExpression, Entity, ObjectPropertyExpression};

use super::WriteError;
use crate::{RenderError, RenderLimits, render::Renderer, render_class_expression};

/// Why an axiom has no place in a document.
pub(super) enum Refusal<'a> {
    /// The grammar has no form for it.
    NoForm {
        construct: &'static str,
        about: About<'a>,
    },
    UnframedAnnotation,
}

/// What the refused axiom is about.
pub(super) enum About<'a> {
    Class(&'a ClassExpression),
    Property(&'a ObjectPropertyExpression),
    Entity(&'a Entity),
}

impl<'a> Refusal<'a> {
    pub(super) const fn no_form<T>(construct: &'static str, about: About<'a>) -> Result<T, Self> {
        Err(Self::NoForm { construct, about })
    }

    /// The error for `axiom`, which names it with full IRIs.
    #[cold]
    pub(super) fn into_error(
        self,
        axiom: &Axiom,
        limits: RenderLimits,
        scope: Option<&Iri<String>>,
    ) -> WriteError {
        match self {
            Self::NoForm { construct, about } => WriteError::Unsupported {
                construct,
                axiom: axiom.kind(),
                about: about.text(limits, scope),
            },
            Self::UnframedAnnotation => WriteError::UnframedAnnotation,
        }
    }
}

impl About<'_> {
    /// The most characters in an error.
    const CHARACTERS: usize = 200;

    fn text(&self, limits: RenderLimits, scope: Option<&Iri<String>>) -> String {
        let Ok(mut text) = self.render(limits, scope) else {
            return "an expression above the limits of the writer".to_owned();
        };
        if let Some((end, _)) = text.char_indices().nth(Self::CHARACTERS) {
            text.truncate(end);
            text.push_str(" ...");
        }
        text
    }

    fn render(
        &self,
        limits: RenderLimits,
        scope: Option<&Iri<String>>,
    ) -> Result<String, RenderError> {
        let mut renderer = Renderer::new(limits, scope)?;
        match self {
            Self::Class(class) => return render_class_expression(class, limits, scope),
            Self::Property(property) => renderer.property(property)?,
            Self::Entity(entity) => renderer.full_iri(entity.iri())?,
        }
        renderer.into_output()
    }
}
