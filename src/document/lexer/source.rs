//! [`Source`]: buffered document bytes that lexemes are read from, with a
//! bounded spill buffer for a token that crosses a read boundary.

use rdf_winnow::Input;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use winnow::Partial;
use winnow::stream::{Stream, StreamIsPartial};

use crate::ReadError;
use crate::tokens::LexFailure;

/// The document input. Reads are back-pressured by the caller: bytes are
/// pulled only when a token needs them.
pub(super) struct Source<R> {
    reader: BufReader<R>,
    /// Bytes of one token that did not fit the reader's buffer. Bounded by
    /// `limit`.
    spill: Vec<u8>,
    limit: usize,
    offset: usize,
}

impl<R: AsyncRead + Unpin> Source<R> {
    pub(super) fn new(source: R, capacity: usize, limit: usize) -> Self {
        Self {
            reader: BufReader::with_capacity(capacity, source),
            spill: Vec::new(),
            limit,
            offset: 0,
        }
    }

    pub(super) fn offset(&self) -> usize {
        self.offset
    }

    /// The buffered bytes, reading more when none are buffered; empty at EOF.
    pub(super) async fn window(&mut self) -> Result<&[u8], ReadError> {
        self.reader.fill_buf().await.map_err(ReadError::Io)
    }

    pub(super) fn consume(&mut self, length: usize) {
        self.reader.consume(length);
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
        let window = self.reader.fill_buf().await.map_err(ReadError::Io)?;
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
            let window = self.reader.fill_buf().await.map_err(ReadError::Io)?;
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
                    self.reader.consume(length);
                    self.offset += length;
                }
                Ok(token) => {
                    if used > self.limit {
                        return Err(ReadError::TokenLimit {
                            limit: self.limit,
                            offset: start,
                        });
                    }
                    self.reader.consume(used - held);
                    self.offset += used - held;
                    return Ok(Ok(token));
                }
                failure => return Ok(failure),
            }
        }
    }
}
