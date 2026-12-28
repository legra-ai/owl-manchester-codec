use std::fmt;

use rdf_structural_model::DocumentPosition;
use tokio::io::AsyncRead;

use super::{ManchesterReader, ReadError};

/// Why reading a document failed, and where.
///
/// The text names the place and the reason. The [`ReadError`] itself is in
/// `error`; `source` gives only what is below it, so a printed chain has each
/// reason once.
#[derive(Debug)]
pub struct ReadFailure {
    /// The byte offset and line of the place that `error` reports, also
    /// inside a class expression or data range.
    ///
    /// `None` when the error says nothing about the document: the source
    /// failed, the reader had stopped already, or [`Limits::depth`] is not a
    /// valid setting. The position does not depend on how the source divides
    /// the document into reads.
    ///
    /// [`Limits::depth`]: crate::Limits::depth
    pub position: Option<DocumentPosition>,
    /// What is wrong.
    pub error: ReadError,
}

impl ReadFailure {
    /// The reader stopped earlier.
    pub(super) const STOPPED: Self = Self {
        position: None,
        error: ReadError::Stopped,
    };
}

impl fmt::Display for ReadFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.position {
            Some(position) => write!(f, "{position}: {}", self.error),
            None => self.error.fmt(f),
        }
    }
}

impl std::error::Error for ReadFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.error.source()
    }
}

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    /// `error` with its place in the document.
    pub(super) fn failure(&self, error: ReadError) -> ReadFailure {
        ReadFailure {
            position: error.offset().map(|offset| self.lexer.position(offset)),
            error,
        }
    }
}
