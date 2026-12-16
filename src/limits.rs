use std::num::NonZeroUsize;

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
