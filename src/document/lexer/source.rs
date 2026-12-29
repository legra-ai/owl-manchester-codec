//! [`Source`]: buffered document bytes that lexemes are read from, with a
//! bounded spill buffer for a token that crosses a read boundary.

use owl_structural_model::CommentTrack;
use rdf_structural_model::DocumentPosition;
use rdf_winnow::Input;
use tokio::io::AsyncRead;
use winnow::Partial;
use winnow::stream::{Stream, StreamIsPartial};

use super::buffers::LexerBuffers;
use super::end_scan::EndScan;
use super::places::Places;
use crate::ReadError;
use crate::read_ahead::ReadAhead;
use crate::tokens::LexFailure;

/// The allocations of a [`Source`].
#[derive(Default)]
pub(super) struct SourceBuffers {
    input: Vec<u8>,
    /// Scratch space for a token that crosses the end of the input buffer.
    spill: Vec<u8>,
    line_feeds: Vec<usize>,
}

/// The document input. Reads are back-pressured by the caller: bytes are
/// pulled only when a token needs them.
pub(super) struct Source<R> {
    pub(super) input: ReadAhead<R>,
    /// Bytes of one token that did not fit the input buffer. Bounded by
    /// `limit`.
    spill: Vec<u8>,
    limit: usize,
    offset: usize,
    pub(super) places: Places,
    pub(super) comments: CommentTrack,
}

impl<R> Source<R> {
    /// Reads `source` in the allocations of `buffers`.
    pub(super) fn new(source: R, buffers: SourceBuffers, limit: usize) -> Self {
        Self {
            input: ReadAhead::new(source, buffers.input),
            spill: buffers.spill,
            limit,
            offset: 0,
            places: Places::new(buffers.line_feeds),
            comments: CommentTrack::default(),
        }
    }

    /// The emptied buffers.
    pub(super) fn into_buffers(mut self) -> SourceBuffers {
        self.spill.clear();
        self.spill.shrink_to(LexerBuffers::MAX_SPILL);
        SourceBuffers {
            input: self.input.into_buffer(),
            spill: self.spill,
            line_feeds: self.places.into_buffer(),
        }
    }

    /// The position of `offset`, which was read before.
    pub(super) fn position(&self, offset: usize) -> DocumentPosition {
        self.places.position(offset, self.input.whole())
    }
}

impl<R: AsyncRead + Unpin> Source<R> {
    pub(super) fn offset(&self) -> usize {
        self.offset
    }

    /// Read once; no byte is left. Callers check that first, because a
    /// future for every token costs more than the check.
    async fn refill(&mut self) -> Result<(), ReadError> {
        self.places.pass(self.input.whole());
        self.offset += self.input.fill().await.map_err(ReadError::Io)?;
        Ok(())
    }

    /// The next byte, unread, reading more when none is buffered; `None` at
    /// EOF.
    pub(super) async fn peek(&mut self) -> Result<Option<u8>, ReadError> {
        if self.input.buffer().is_empty() {
            self.refill().await?;
        }
        Ok(self.input.buffer().first().copied())
    }

    /// Where the comment at the current offset starts.
    pub(super) fn comment_position(&mut self) -> DocumentPosition {
        self.places
            .comment_position(self.offset, self.input.whole())
    }

    /// Where the event read last starts.
    pub(super) fn event_position(&mut self) -> DocumentPosition {
        self.places.event_position(self.input.whole())
    }

    pub(super) fn consume(&mut self, length: usize) {
        self.input.consume(length);
        self.offset += length;
    }

    /// Skip whitespace, reading as needed. Returns the next byte, unread.
    pub(super) async fn skip_whitespace(&mut self) -> Result<Option<u8>, ReadError> {
        loop {
            if let Some(next) = self.skip_buffered_whitespace() {
                return Ok(Some(next));
            }
            self.refill().await?;
            if self.input.buffer().is_empty() {
                return Ok(None);
            }
        }
    }

    /// Skip whitespace in the buffer. Returns the next byte, unread, if one
    /// is buffered.
    #[inline]
    pub(super) fn skip_buffered_whitespace(&mut self) -> Option<u8> {
        let buffer = self.input.buffer();
        let is_blank = |byte: &u8| matches!(byte, b' ' | b'\t' | b'\r' | b'\n');
        let content = buffer.iter().position(|byte| !is_blank(byte));
        let blank = content.unwrap_or(buffer.len());
        if self.comments.is_capturing() {
            self.comments.space(&buffer[..blank]);
        }
        let next = content.map(|at| buffer[at]);
        self.consume(blank);
        next
    }

    /// [`Self::lex`] when the buffer holds the whole token; `None` when it
    /// may not. A future for every token costs more than this check.
    #[inline]
    pub(super) fn lex_buffered<T>(
        &mut self,
        read: &mut impl FnMut(&mut Input<'_>) -> Result<T, LexFailure>,
    ) -> Option<Result<Result<T, LexFailure>, ReadError>> {
        if self.input.buffer().is_empty() {
            return None;
        }
        self.lex_window(read)
    }

    /// One byte more than a token may have shows that it has ended. Never
    /// looking further makes the outcome independent of what is buffered.
    const fn most_bytes(&self) -> usize {
        self.limit.saturating_add(1)
    }

    #[cold]
    const fn too_long(&self) -> ReadError {
        ReadError::TokenLimit {
            limit: self.limit,
            offset: self.offset,
        }
    }

    /// Read a token from the buffer, which is empty only at EOF. `None` when
    /// the token may go on after it.
    #[inline]
    fn lex_window<T>(
        &mut self,
        read: &mut impl FnMut(&mut Input<'_>) -> Result<T, LexFailure>,
    ) -> Option<Result<Result<T, LexFailure>, ReadError>> {
        let window = self.input.buffer();
        let window = &window[..window.len().min(self.most_bytes())];
        let mut input: Input<'_> = Partial::new(window);
        if window.is_empty() {
            let _ = input.complete();
        }
        match read(&mut input) {
            Err(LexFailure::Incomplete) if window.len() > self.limit => Some(Err(self.too_long())),
            Err(LexFailure::Incomplete) if !window.is_empty() => None,
            Ok(token) => {
                let used = window.len() - input.eof_offset();
                if used > self.limit {
                    return Some(Err(self.too_long()));
                }
                self.consume(used);
                Some(Ok(Ok(token)))
            }
            failure => Some(Ok(failure)),
        }
    }

    /// Read one token with `read` from the bytes at the current offset.
    ///
    /// `read` sees partial input until EOF. When it needs more bytes than the
    /// reader buffers, the token's bytes are gathered in the spill buffer, up
    /// to the token limit, and `read` runs again on them.
    pub(super) async fn lex<T>(
        &mut self,
        mut read: impl FnMut(&mut Input<'_>) -> Result<T, LexFailure>,
    ) -> Result<Result<T, LexFailure>, ReadError> {
        let start = self.offset;
        let most = self.most_bytes();
        if self.input.buffer().is_empty() {
            self.refill().await?;
        }
        if let Some(result) = self.lex_window(&mut read) {
            return result;
        }
        self.spill.clear();
        let mut end = EndScan::new();
        loop {
            if self.input.buffer().is_empty() {
                self.refill().await?;
            }
            let window = self.input.buffer();
            let eof = window.is_empty();
            let held = self.spill.len();
            let taken = window.len().min(most.saturating_sub(held));
            self.spill.extend_from_slice(&window[..taken]);
            let due = end.is_due(&self.spill) || eof || self.spill.len() > self.limit;
            if !due {
                self.consume(taken);
                continue;
            }
            let mut input: Input<'_> = Partial::new(&self.spill);
            if eof {
                let _ = input.complete();
            }
            let result = read(&mut input);
            let used = self.spill.len() - input.eof_offset();
            match result {
                Err(LexFailure::Incomplete) if !eof => {
                    if self.spill.len() > self.limit {
                        return Err(ReadError::TokenLimit {
                            limit: self.limit,
                            offset: start,
                        });
                    }
                    self.consume(taken);
                }
                Ok(token) => {
                    if used > self.limit {
                        return Err(ReadError::TokenLimit {
                            limit: self.limit,
                            offset: start,
                        });
                    }
                    self.consume(used - held);
                    return Ok(Ok(token));
                }
                Err(failure) => {
                    let before = &self.spill[..failure.at()];
                    self.places.refuse_after(start, before, self.input.whole());
                    return Ok(Err(failure));
                }
            }
        }
    }
}
