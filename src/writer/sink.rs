use std::io::Write;

use iri_rfc3987::Iri;
use tokio::io::{AsyncWrite, AsyncWriteExt};

use super::{WriteError, event::EventWriter};
use crate::{DocumentEvent, RenderLimits};

/// Streaming writer for [`DocumentEvent`]s into a blocking sink.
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
/// `limits.output_bytes` bounds the text of one event. Every operand uses
/// full IRIs. A failed render writes nothing and the writer may continue.
/// A failed sink write stops the writer.
pub struct ManchesterWriter<W> {
    sink: W,
    events: EventWriter,
    stopped: bool,
}

impl<W: Write> ManchesterWriter<W> {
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

    pub fn write_event(&mut self, event: &DocumentEvent) -> Result<(), WriteError> {
        if self.stopped {
            return Err(WriteError::Stopped);
        }
        let text = self.events.render(event)?;
        self.stopped = true;
        self.sink.write_all(text.as_bytes())?;
        if self.events.is_done() {
            self.sink.flush()?;
        }
        self.stopped = false;
        Ok(())
    }

    /// Return the sink after the `End` event.
    pub fn finish(self) -> Result<W, WriteError> {
        finished(self.stopped, &self.events)?;
        Ok(self.sink)
    }
}

/// Tokio counterpart of [`ManchesterWriter`] with the same framing policy.
///
/// Dropping an in-flight call can leave a partial event in the sink, so
/// later calls refuse to resume.
pub struct AsyncManchesterWriter<W> {
    sink: W,
    events: EventWriter,
    stopped: bool,
}

impl<W: AsyncWrite + Unpin> AsyncManchesterWriter<W> {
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
        finished(self.stopped, &self.events)?;
        Ok(self.sink)
    }
}

fn finished(stopped: bool, events: &EventWriter) -> Result<(), WriteError> {
    if stopped {
        return Err(WriteError::Stopped);
    }
    if !events.is_done() {
        return Err(WriteError::Incomplete);
    }
    Ok(())
}
