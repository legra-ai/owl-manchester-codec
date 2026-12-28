use std::fmt;

use owl_structural_model::StructuralModelError;

use crate::{Limits, NameRole};

/// Parse failures carry source byte offsets where applicable.
#[derive(Debug)]
pub enum ParseError {
    InputLimit {
        limit: usize,
    },
    IriLimit {
        limit: usize,
        offset: usize,
    },
    InvalidDepth,
    DepthLimit {
        limit: usize,
        offset: usize,
    },
    Syntax {
        expected: &'static str,
        offset: usize,
    },
    Unsupported {
        offset: usize,
    },
    Unresolved {
        role: NameRole,
        offset: usize,
    },
    AmbiguousProperty {
        offset: usize,
    },
    UnresolvedProperty {
        offset: usize,
    },
    ResolutionMismatch {
        offset: usize,
    },
    /// The names, literals and nested expressions take more than `limit`
    /// bytes once names are resolved.
    ExpandedLimit {
        limit: usize,
        offset: usize,
    },
    Structure(StructuralModelError),
}

impl ParseError {
    /// The byte of the input at which parsing failed, if the error is about
    /// one place. `DocumentPosition::START.after(&input.as_bytes()[..offset])`
    /// tells its line.
    #[must_use]
    pub const fn offset(&self) -> Option<usize> {
        match self {
            Self::IriLimit { offset, .. }
            | Self::DepthLimit { offset, .. }
            | Self::Syntax { offset, .. }
            | Self::Unsupported { offset }
            | Self::Unresolved { offset, .. }
            | Self::AmbiguousProperty { offset }
            | Self::UnresolvedProperty { offset }
            | Self::ResolutionMismatch { offset }
            | Self::ExpandedLimit { offset, .. } => Some(*offset),
            Self::InputLimit { .. } | Self::InvalidDepth | Self::Structure(_) => None,
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.reason().fmt(f)?;
        match self.offset() {
            Some(offset) => write!(f, " at byte {offset}"),
            None => Ok(()),
        }
    }
}

/// The text of an error without its place, for an error that names a place in
/// a larger document.
pub(crate) struct Reason<'a>(&'a ParseError);

impl ParseError {
    pub(crate) const fn reason(&self) -> Reason<'_> {
        Reason(self)
    }
}

impl fmt::Display for Reason<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            ParseError::InputLimit { limit } => write!(f, "expression exceeds {limit} bytes"),
            ParseError::IriLimit { limit, .. } => write!(f, "IRI exceeds {limit} bytes"),
            ParseError::InvalidDepth => {
                write!(f, "nesting limit must be at most {}", Limits::MAX_DEPTH)
            }
            ParseError::DepthLimit { limit, .. } => {
                write!(f, "expression exceeds nesting limit {limit}")
            }
            ParseError::Syntax { expected, .. } => write!(f, "expected {expected}"),
            ParseError::Unsupported { .. } => f.write_str("unsupported Manchester construct"),
            ParseError::Unresolved { role, .. } => write!(f, "unresolved {role:?} name"),
            ParseError::AmbiguousProperty { .. } => {
                f.write_str("both object and data property roles confirmed")
            }
            ParseError::UnresolvedProperty { .. } => {
                f.write_str("unresolved object or data property")
            }
            ParseError::ResolutionMismatch { .. } => f.write_str("resolver changed a fixed IRI"),
            ParseError::ExpandedLimit { limit, .. } => write!(
                f,
                "expression exceeds {limit} bytes once names are resolved"
            ),
            ParseError::Structure(error) => error.fmt(f),
        }
    }
}

/// The text contains that of the error below it, so `source` goes on with the
/// source of that error: a printed chain has each reason once.
impl std::error::Error for ParseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Structure(error) => error.source(),
            _ => None,
        }
    }
}
