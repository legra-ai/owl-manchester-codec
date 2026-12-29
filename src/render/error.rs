use std::{fmt, num::NonZeroUsize};

use crate::Limits;

/// Bounds for one rendered UTF-8 editor field.
#[derive(Clone, Copy, Debug)]
pub struct RenderLimits {
    pub output_bytes: NonZeroUsize,
    pub iri_bytes: NonZeroUsize,
    /// Maximum parser nesting in the emitted field. At most
    /// [`Limits::MAX_DEPTH`].
    /// Each filler, each operand of `not` and each pair of brackets counts.
    pub depth: usize,
}

/// Failure to render a structural value within the supported syntax and limits.
#[derive(Debug, PartialEq, Eq)]
pub enum RenderError {
    OutputLimit { limit: usize },
    IriLimit { limit: usize },
    InvalidDepth,
    DepthLimit { limit: usize },
    BlankNodeScope,
    BlankNodeLabel,
    Unsupported,
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutputLimit { limit } => write!(f, "rendered expression exceeds {limit} bytes"),
            Self::IriLimit { limit } => write!(f, "IRI exceeds {limit} bytes"),
            Self::InvalidDepth => write!(f, "nesting limit must be at most {}", Limits::MAX_DEPTH),
            Self::DepthLimit { limit } => {
                write!(f, "expression has more than {limit} nested levels; ")?;
                if *limit < Limits::MAX_DEPTH {
                    write!(
                        f,
                        "raise `RenderLimits::depth`, at most to {}, or ",
                        Limits::MAX_DEPTH
                    )?;
                }
                f.write_str("give a nested expression a name of its own")
            }
            Self::BlankNodeScope => f.write_str("anonymous individual requires its document scope"),
            Self::BlankNodeLabel => {
                f.write_str("anonymous individual label is not valid Manchester syntax")
            }
            Self::Unsupported => f.write_str("Manchester rendering is unsupported for this form"),
        }
    }
}

impl std::error::Error for RenderError {}
