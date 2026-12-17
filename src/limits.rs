use std::num::NonZeroUsize;

use crate::ParseError;

pub(crate) const MAX_DEPTH: usize = 32;

/// Input, resolution, and recursion bounds for one editor expression.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub input_bytes: NonZeroUsize,
    pub iri_bytes: NonZeroUsize,
    /// Maximum nested groups, complement operators, and restriction fillers.
    /// The implementation accepts limits between 0 and 32.
    pub depth: usize,
}

impl Limits {
    /// Refuse input over the byte limit and a depth limit over
    /// [`MAX_DEPTH`].
    pub(crate) fn admit(self, source_bytes: usize) -> Result<(), ParseError> {
        if source_bytes > self.input_bytes.get() {
            return Err(ParseError::InputLimit {
                limit: self.input_bytes.get(),
            });
        }
        if self.depth > MAX_DEPTH {
            return Err(ParseError::InvalidDepth);
        }
        Ok(())
    }
}
