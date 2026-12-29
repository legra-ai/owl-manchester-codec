use std::{fmt, io};

use iri_rfc3987::Iri;
use owl_structural_model::AxiomKind;

use crate::{RenderError, ReportedName};

/// Failure to write one document event as Manchester syntax.
#[derive(Debug)]
pub enum WriteError {
    /// The sink failed.
    Io(io::Error),
    /// An operand is outside the renderer's supported syntax or limits.
    Render(RenderError),
    /// The event cannot appear at this point of a Manchester document.
    OutOfOrder {
        event: &'static str,
        expected: &'static str,
    },
    /// The prefix name or its namespace cannot be read back.
    PrefixDeclaration { name: String },
    /// The grammar pre-defines `rdf:`, `rdfs:`, `owl:` and `xsd:`, so none of
    /// them can be declared for another namespace.
    StandardPrefix {
        name: String,
        /// The namespace that was asked for.
        namespace: Box<Iri<String>>,
        /// The one that the prefix always has.
        standard: &'static str,
    },
    /// Manchester syntax has no form for this axiom.
    Unsupported {
        /// What the syntax lacks.
        construct: &'static str,
        axiom: AxiomKind,
        /// The entity or expression that the axiom is about, in Manchester
        /// syntax with full IRIs; at most the first 200 characters.
        about: String,
    },
    /// An IRI annotation subject has no open frame for that IRI.
    ///
    /// The writer cannot choose an entity kind for a new frame from an IRI
    /// alone, and a frame header would add a declaration.
    UnframedAnnotation,
    /// The sink was finished before the `End` event.
    Incomplete,
    /// An earlier write failed or was cancelled, so the output is incomplete.
    Stopped,
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "Manchester output failed: {error}"),
            Self::Render(error) => write!(f, "{error}"),
            Self::OutOfOrder { event, expected } => {
                write!(f, "{event} event out of order; expected {expected}")
            }
            Self::PrefixDeclaration { name } => {
                write!(f, "prefix {name:?} cannot be declared in Manchester syntax")
            }
            Self::StandardPrefix {
                name,
                namespace,
                standard,
            } => write!(
                f,
                "prefix `{name}:` always stands for <{standard}> and cannot be declared for {}",
                ReportedName::shown(namespace)
            ),
            Self::Unsupported {
                construct,
                axiom,
                about,
            } => write!(
                f,
                "Manchester syntax cannot express {construct}: {axiom:?} about {about}"
            ),
            Self::UnframedAnnotation => {
                f.write_str("annotation assertion about an IRI without an open frame for it")
            }
            Self::Incomplete => f.write_str("document finished before its End event"),
            Self::Stopped => f.write_str("writer stopped after a failed or cancelled event"),
        }
    }
}

/// The text contains that of the error below it, so `source` goes on with the
/// source of that error: a printed chain has each reason once.
impl std::error::Error for WriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => error.source(),
            Self::Render(error) => error.source(),
            _ => None,
        }
    }
}

impl From<RenderError> for WriteError {
    fn from(error: RenderError) -> Self {
        Self::Render(error)
    }
}

impl From<io::Error> for WriteError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
