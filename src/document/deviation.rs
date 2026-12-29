//! The forms outside the W3C grammar that the OWL API writes.

use owl_structural_model::Entity;
use rdf_structural_model::DocumentPosition;
use tokio::io::AsyncRead;

use super::{ManchesterReader, ReadError};

/// A form that the OWL API, and so Protégé and ROBOT, writes and that is not
/// in the W3C grammar. Its meaning is clear.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GrammarDeviation {
    /// Commas between the properties of `HasKey:`.
    KeyCommas,
    /// A class expression after `Class:`, for axioms about it.
    ClassExpressionFrame,
    /// `inverse (p)` after `ObjectProperty:`, for axioms about it.
    InversePropertyFrame,
    /// The annotations of a declaration, between the keyword of the frame and
    /// the name.
    AnnotationsBeforeName,
}

impl GrammarDeviation {
    pub(super) const fn describe(self) -> &'static str {
        match self {
            Self::KeyCommas => "a comma between the properties of HasKey:",
            Self::ClassExpressionFrame => "a class expression after Class:",
            Self::InversePropertyFrame => "an inverse property after ObjectProperty:",
            Self::AnnotationsBeforeName => "annotations before the name of a frame",
        }
    }
}

/// One place where a document has a [`GrammarDeviation`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deviation {
    pub construct: GrammarDeviation,
    /// Where the form starts: at the first comma, the expression, `inverse`,
    /// or `Annotations:`.
    pub position: DocumentPosition,
    /// The entity that the frame is about. `None` when it is about a class
    /// expression or an inverse property.
    pub subject: Option<Entity>,
}

/// Receives every [`Deviation`].
pub(super) type OnDeviation = dyn FnMut(Deviation) + Send;

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    /// Read the forms of [`GrammarDeviation`] too, and report each one.
    ///
    /// Without this they are [`ReadError::OwlApiForm`]. The axioms are the
    /// ones that the OWL API means: a frame about a class expression or an
    /// inverse property declares nothing, and annotations before a name are
    /// those of its declaration. `on_deviation` is called before the event
    /// with the form is returned, once for each frame or `HasKey:`.
    ///
    /// A frame about a class expression also needs
    /// [`Self::with_class_expressions`] or [`Self::with_declared_properties`].
    /// Set it for the first pass as well: [`Self::declared_properties`] and
    /// [`Self::summary`] read the forms then, and report nothing.
    #[must_use]
    pub fn with_owl_api_forms(
        mut self,
        on_deviation: impl FnMut(Deviation) + Send + 'static,
    ) -> Self {
        self.on_deviation = Some(Box::new(on_deviation));
        self
    }

    /// The place of a form at `offset`, or the error if the caller does not
    /// read such forms.
    pub(super) fn owl_api_form(
        &self,
        construct: GrammarDeviation,
        offset: usize,
    ) -> Result<DocumentPosition, ReadError> {
        if self.on_deviation.is_none() {
            return Err(ReadError::OwlApiForm { construct, offset });
        }
        Ok(self.lexer.position(offset))
    }

    pub(super) fn report(&mut self, deviation: Deviation) {
        if let Some(on_deviation) = &mut self.on_deviation {
            on_deviation(deviation);
        }
    }
}
