use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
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
/// Prefix declarations keep their full namespace IRIs. Every later IRI is
/// written as a prefixed name when a declared namespace (the longest one)
/// leaves a SPARQL 1.0 `PN_LOCAL` local part, and as `<full IRI>` otherwise.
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

    /// Write one event.
    ///
    /// Dropping the future once it was polled and before it is ready stops
    /// the writer: every later call returns [`WriteError::Stopped`].
    pub async fn write_event(&mut self, event: &DocumentEvent) -> Result<(), WriteError> {
        if self.stopped {
            return Err(WriteError::Stopped);
        }
        let text = self.events.render(event)?;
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
