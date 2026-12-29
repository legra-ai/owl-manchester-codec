//! Reading comments with what they belong to.

use std::num::NonZeroUsize;

use owl_structural_model::{Comment, CommentPlace, EventRole, Occurrences};
use tokio::io::AsyncRead;

use super::{DocumentEvent, ManchesterReader};

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    /// Keep the comments, for [`Self::take_comments`]. Set this before
    /// reading. At most `limit` bytes of comments are held, those that were
    /// not taken yet included; more is
    /// [`ReadError::CommentLimit`](crate::ReadError::CommentLimit).
    #[must_use]
    pub fn with_comments(mut self, limit: NonZeroUsize) -> Self {
        self.lexer.comments_mut().capture(limit);
        self
    }

    /// The comments whose place is known and that were not taken yet, in the
    /// order of the document. Call it after every event, [`End`] included;
    /// then none is missing.
    ///
    /// A comment with a line of its own belongs to the event that comes
    /// next. A comment at the end of a line belongs to the event that ends
    /// there, the last one if there are several; it can come with the event
    /// after that. A comment between the tokens of an event is within it,
    /// also one between the keyword of a clause and its first item. Comments
    /// before the first prefix belong to the document, as do those before a
    /// header without prefixes if an empty line follows. The syntax does not
    /// mark the end of an ontology, so the comments after the last axiom are
    /// above [`End`].
    ///
    /// The place does not depend on the layout, so an indented comment after
    /// the last clause of a frame is above the next frame.
    /// [`Comment::indent`] and [`Comment::follows_empty_line`] tell what is
    /// before it in the text, for a program that decides otherwise.
    ///
    /// [`End`]: crate::DocumentEvent::End
    #[must_use]
    pub fn take_comments(&mut self) -> Vec<(CommentPlace, Comment)> {
        self.lexer.comments_mut().take()
    }

    /// The number of comments that were read so far, kept or not: after
    /// [`DocumentEvent::End`](crate::DocumentEvent::End), all of them.
    pub const fn comments(&self) -> Occurrences {
        self.lexer.comments().seen()
    }

    /// Give the comments of `event`, which was just read, their place.
    #[inline]
    pub(super) fn end_event(&mut self, event: &DocumentEvent) {
        if !self.lexer.comments().is_capturing() {
            return;
        }
        let role = match event {
            DocumentEvent::Prefix { .. } => EventRole::Prefix,
            DocumentEvent::End => EventRole::End,
            _ => EventRole::Content,
        };
        let is_ahead = self.lookahead.is_some();
        self.lexer.comments_mut().event(role, is_ahead);
    }
}
