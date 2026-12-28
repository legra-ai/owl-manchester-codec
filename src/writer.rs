//! Streaming Manchester document writer.
//!
//! See [`ManchesterWriter`] for the framing policy.

mod annotation;
mod clause;
mod comments;
mod error;
mod event;
mod miscellaneous;
mod placement;
mod prefixes;
mod refusal;
mod sink;
mod subject;

pub use error::WriteError;
pub(crate) use prefixes::WriterPrefixes;
pub use sink::ManchesterWriter;
