//! [`Source`]: buffered document bytes that lexemes are read from, with a
//! bounded spill buffer for a token that crosses a read boundary.

use rdf_winnow::Input;
use tokio::io::AsyncRead;
use winnow::Partial;
use winnow::stream::{Stream, StreamIsPartial};

use super::buffers::LexerBuffers;
use crate::ReadError;
use crate::read_ahead::ReadAhead;
use crate::tokens::LexFailure;

/// The document input. Reads are back-pressured by the caller: bytes are
/// pulled only when a token needs them.
pub(super) struct Source<R> {
    pub(super) input: ReadAhead<R>,
    /// Bytes of one token that did not fit the input buffer. Bounded by
    /// `limit`.
    spill: Vec<u8>,
    limit: usize,
    offset: usize,
}

impl<R> Source<R> {
    /// Reads `source` in the allocations of `buffer` and `spill`.
    pub(super) fn new(source: R, buffer: Vec<u8>, spill: Vec<u8>, limit: usize) -> Self {
        Self {
            input: ReadAhead::new(source, buffer),
            spill,
            limit,
            offset: 0,
        }
    }

    /// The emptied input and spill buffers.
    pub(super) fn into_buffers(mut self) -> (Vec<u8>, Vec<u8>) {
        self.spill.clear();
        self.spill.shrink_to(LexerBuffers::MAX_SPILL);
        (self.input.into_buffer(), self.spill)
    }
}

impl<R: AsyncRead + Unpin> Source<R> {
    pub(super) fn offset(&self) -> usize {
        self.offset
    }

    /// The buffered bytes, reading more when none are buffered; empty at EOF.
    pub(super) async fn window(&mut self) -> Result<&[u8], ReadError> {
        if self.input.buffer().is_empty() {
            self.input.fill().await.map_err(ReadError::Io)?;
        }
        Ok(self.input.buffer())
    }

    pub(super) fn consume(&mut self, length: usize) {
        self.input.consume(length);
        self.offset += length;
    }

    /// Skip whitespace, reading as needed. Returns the next byte, unread.
    pub(super) async fn skip_whitespace(&mut self) -> Result<Option<u8>, ReadError> {
        loop {
            let window = self.window().await?;
            let blank = window
                .iter()
                .take_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
                .count();
            let next = window.get(blank).copied();
            let empty = window.is_empty();
            self.consume(blank);
            if next.is_some() || empty {
                return Ok(next);
            }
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
        if self.input.buffer().is_empty() {
            self.input.fill().await.map_err(ReadError::Io)?;
        }
        let window = self.input.buffer();
        let mut input: Input<'_> = Partial::new(window);
        if window.is_empty() {
            let _ = input.complete();
        }
        match read(&mut input) {
            Err(LexFailure::Incomplete) if !window.is_empty() => {}
            result => {
                let used = window.len() - input.eof_offset();
                if result.is_ok() {
                    if used > self.limit {
                        return Err(ReadError::TokenLimit {
                            limit: self.limit,
                            offset: start,
                        });
                    }
                    self.consume(used);
                }
                return Ok(result);
            }
        }
        self.spill.clear();
        loop {
            self.input.fill().await.map_err(ReadError::Io)?;
            let window = self.input.buffer();
            let eof = window.is_empty();
            let held = self.spill.len();
            if window.len() > self.limit.saturating_sub(held) + 1 {
                self.spill.extend_from_slice(&window[..=self.limit - held]);
            } else {
                self.spill.extend_from_slice(window);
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
                    let length = self.spill.len() - held;
                    self.input.consume(length);
                    self.offset += length;
                }
                Ok(token) => {
                    if used > self.limit {
                        return Err(ReadError::TokenLimit {
                            limit: self.limit,
                            offset: start,
                        });
                    }
                    self.input.consume(used - held);
                    self.offset += used - held;
                    return Ok(Ok(token));
                }
                failure => return Ok(failure),
            }
        }
    }
}
