use std::num::NonZeroUsize;

use crate::ParseError;

/// Input, resolution, and recursion bounds for one editor expression.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub input_bytes: NonZeroUsize,
    pub iri_bytes: NonZeroUsize,
    /// Maximum nested groups, complement operators, and restriction fillers.
    /// At most [`Self::MAX_DEPTH`].
    pub depth: usize,
}

impl Limits {
    /// The largest nesting limit that can be set, for expressions and for
    /// annotations.
    pub const MAX_DEPTH: usize = 256;

    /// The nesting of annotations that is allowed by default.
    pub(crate) const ANNOTATION_DEPTH: usize = 64;

    /// The nesting limit `depth`, or the largest one if that is less.
    pub(crate) const fn capped(depth: NonZeroUsize) -> usize {
        if depth.get() < Self::MAX_DEPTH {
            depth.get()
        } else {
            Self::MAX_DEPTH
        }
    }

    /// Refuse input over the byte limit and a depth limit over
    /// [`Self::MAX_DEPTH`].
    pub(crate) fn admit(self, source_bytes: usize) -> Result<(), ParseError> {
        if source_bytes > self.input_bytes.get() {
            return Err(ParseError::InputLimit {
                limit: self.input_bytes.get(),
            });
        }
        if self.depth > Self::MAX_DEPTH {
            return Err(ParseError::InvalidDepth);
        }
        Ok(())
    }
}
