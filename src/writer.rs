//! Streaming Manchester document writer.
//!
//! See [`ManchesterWriter`] for the framing policy.

mod annotation;
mod built_in;
mod clause;
mod comments;
mod error;
mod event;
mod forms;
mod miscellaneous;
mod placement;
mod prefixes;
mod refusal;
mod sink;
mod subject;

pub(crate) use built_in::BuiltInName;
pub use error::WriteError;
use forms::WriterForms;
pub(crate) use prefixes::WriterPrefixes;
pub use sink::ManchesterWriter;
