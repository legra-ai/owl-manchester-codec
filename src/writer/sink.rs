use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_structural_model::{Comment, EventComments};
use tokio::io::{AsyncWrite, AsyncWriteExt};

use super::{WriteError, event::EventWriter};
use crate::{DocumentEvent, Limits, RenderLimits};

/// Streaming writer for [`DocumentEvent`]s into a Tokio sink.
///
/// It consumes the reader's event stream in order and keeps only the open
/// frame subject, so memory does not grow with the ontology. Consecutive
/// axioms about the same frame subject share one frame; any other axiom
/// starts a new frame or, for the miscellaneous forms, closes the frame.
/// Two-operand equivalence, disjointness and individual relations become
/// clauses of the open frame when it is the frame of one operand and
/// miscellaneous axioms otherwise.
///
/// A frame header maps back to a declaration. A declaration event always
/// writes a new header, so a stream from [`crate::ManchesterReader`] reads
/// back to the same axiom multiset. When another axiom starts a frame that
/// the stream did not declare, the reread document gains that declaration.
///
/// Prefix declarations keep their full namespace IRIs, and those of the
/// ontology, its version and its imports are also written in full, as the OWL
/// API does. Every other IRI is written as a prefixed name when a declared
/// namespace (the longest one) leaves a SPARQL 1.0 `PN_LOCAL` local part, and
/// as `<full IRI>` otherwise.
/// Undeclared standard prefixes are not used. A redeclared prefix name is
/// refused.
///
/// `limits.output_bytes` bounds the text of one event. A failed render
/// writes nothing and the writer may continue.
/// A failed sink write stops the writer.
///
/// Dropping an in-flight call can leave a partial event in the sink, so
/// later calls refuse to resume.
pub struct ManchesterWriter<W> {
    sink: W,
    events: EventWriter,
    stopped: bool,
}

impl<W: AsyncWrite + Unpin> ManchesterWriter<W> {
    pub fn new(sink: W, limits: RenderLimits) -> Result<Self, WriteError> {
        Ok(Self {
            sink,
            events: EventWriter::new(limits)?,
            stopped: false,
        })
    }

    /// Set the document scope of the anonymous individuals to be written.
    #[must_use]
    pub fn with_blank_scope(mut self, scope: Iri<String>) -> Self {
        self.events.set_blank_scope(scope);
        self
    }

    /// Set how deep annotations on annotations may nest (default: 64). A
    /// depth above [`Limits::MAX_DEPTH`] is lowered to it.
    #[must_use]
    pub const fn with_annotation_depth_limit(mut self, depth: NonZeroUsize) -> Self {
        self.events.set_annotation_depth(Limits::capped(depth));
        self
    }

    /// Open a clause, or another axiom or annotation, that is longer than
    /// `characters` over several lines, each step indented by four spaces.
    /// Without this, each is one line.
    ///
    /// The indentation counts, and a comment beside the axiom does not. Some
    /// things are never divided, such as a literal, so a line can still be
    /// longer. The README has the rules. The spaces count for
    /// [`RenderLimits::output_bytes`]. The text on one line, the opened one
    /// and the places of its operands are held together, so an event can take
    /// several times that limit.
    #[must_use]
    pub fn with_line_width(mut self, characters: NonZeroUsize) -> Self {
        self.events.set_line_width(characters.get());
        self
    }

    /// Write one event.
    ///
    /// Dropping the future once it was polled and before it is ready stops
    /// the writer: every later call returns [`WriteError::Stopped`].
    pub async fn write_event(&mut self, event: &DocumentEvent) -> Result<(), WriteError> {
        self.write_commented(event, EventComments::default()).await
    }

    /// Write one event with the comments above and beside it. The output
    /// limit is for all of them together, and if the event is refused, no
    /// comment is written. A comment above an axiom that opens a frame is
    /// above the frame.
    ///
    /// A comment ends with its line in this syntax. So one of several lines
    /// becomes as many comments, and of those beside the event only the
    /// first stays there, if it is a single line. The others go above it. An
    /// empty line follows a comment that is
    /// [detached](Comment::is_detached).
    pub async fn write_commented(
        &mut self,
        event: &DocumentEvent,
        comments: EventComments<'_>,
    ) -> Result<(), WriteError> {
        if self.stopped {
            return Err(WriteError::Stopped);
        }
        let text = self.events.render(event, comments)?;
        self.deliver(&text).await
    }

    /// Write comments that belong to no event, each on lines of its own:
    /// those of the document before its first event or after
    /// [`DocumentEvent::End`]. An empty line follows one that is
    /// [detached](Comment::is_detached).
    ///
    /// Together they are limited as one event is. The syntax does not mark
    /// the end of an ontology, so a reader takes the comments after the last
    /// axiom as those above [`DocumentEvent::End`].
    pub async fn write_comments(&mut self, comments: &[Comment]) -> Result<(), WriteError> {
        if self.stopped {
            return Err(WriteError::Stopped);
        }
        let text = self.events.comments(comments)?;
        self.deliver(&text).await
    }

    /// Write an empty line, to set apart groups of axioms for example. Nothing
    /// is written if there is one already, or at the start of the document.
    ///
    /// A comment that comes last before it reads back as
    /// [detached](Comment::is_detached).
    pub async fn write_empty_line(&mut self) -> Result<(), WriteError> {
        if self.stopped {
            return Err(WriteError::Stopped);
        }
        if self.events.is_spaced() {
            return Ok(());
        }
        self.deliver("\n").await?;
        self.events.spaced();
        Ok(())
    }

    async fn deliver(&mut self, text: &str) -> Result<(), WriteError> {
        self.stopped = true;
        self.sink.write_all(text.as_bytes()).await?;
        if self.events.is_done() {
            self.sink.flush().await?;
        }
        self.stopped = false;
        Ok(())
    }

    /// Return the sink after the `End` event.
    pub fn finish(self) -> Result<W, WriteError> {
        self.check_finished()?;
        Ok(self.sink)
    }

    fn check_finished(&self) -> Result<(), WriteError> {
        if self.stopped {
            return Err(WriteError::Stopped);
        }
        if !self.events.is_done() {
            return Err(WriteError::Incomplete);
        }
        Ok(())
    }
}
