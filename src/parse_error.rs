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
        match self {
            Self::InputLimit { limit } => write!(f, "expression exceeds {limit} bytes"),
            Self::IriLimit { limit, offset } => {
                write!(f, "IRI at byte {offset} exceeds {limit} bytes")
            }
            Self::InvalidDepth => {
                write!(f, "nesting limit must be at most {}", Limits::MAX_DEPTH)
            }
            Self::DepthLimit { limit, offset } => write!(
                f,
                "expression exceeds nesting limit {limit} at byte {offset}"
            ),
            Self::Syntax { expected, offset } => write!(f, "expected {expected} at byte {offset}"),
            Self::Unsupported { offset } => {
                write!(f, "unsupported Manchester construct at byte {offset}")
            }
            Self::Unresolved { role, offset } => {
                write!(f, "unresolved {role:?} name at byte {offset}")
            }
            Self::AmbiguousProperty { offset } => {
                write!(
                    f,
                    "both object and data property roles confirmed at byte {offset}"
                )
            }
            Self::UnresolvedProperty { offset } => {
                write!(f, "unresolved object or data property at byte {offset}")
            }
            Self::ResolutionMismatch { offset } => {
                write!(f, "resolver changed a fixed IRI at byte {offset}")
            }
            Self::ExpandedLimit { limit, offset } => {
                write!(
                    f,
                    "expression exceeds {limit} bytes once names are resolved, at byte {offset}"
                )
            }
            Self::Structure(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ParseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Structure(error) => Some(error),
            _ => None,
        }
    }
}
