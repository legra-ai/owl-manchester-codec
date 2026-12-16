use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

use super::ReadError;

mod operand;
use crate::literal::is_quoted_escape;
pub(super) use operand::Operand;

pub(super) enum Kind {
    FullIri(String),
    Word(String),
    Quoted(String),
    DatatypeMarker,
    Comma,
    OpenGroup,
    OpenEnumeration,
    OpenFacet,
}

pub(super) struct Token {
    pub kind: Kind,
    pub offset: usize,
}

pub(super) struct Lexer<R> {
    source: BufReader<R>,
    limit: usize,
    offset: usize,
    eof: bool,
}

impl<R: AsyncRead + Unpin> Lexer<R> {
    pub fn new(source: R, capacity: usize, limit: usize) -> Self {
        Self {
            source: BufReader::with_capacity(capacity, source),
            limit,
            offset: 0,
            eof: false,
        }
    }

    pub fn offset(&self) -> usize {
        self.offset
    }

    pub async fn next(&mut self) -> Result<Option<Token>, ReadError> {
        while let Some(byte) = self.peek().await? {
            let offset = self.offset;
            let kind = match byte {
                b' ' | b'\t' | b'\r' | b'\n' => {
                    self.skip_whitespace().await?;
                    continue;
                }
                b'#' => {
                    self.take_until(offset, |byte| matches!(byte, b'\r' | b'\n'))
                        .await?;
                    continue;
                }
                b',' | b'(' | b'{' | b'[' => {
                    self.advance();
                    match byte {
                        b',' => Kind::Comma,
                        b'(' => Kind::OpenGroup,
                        b'{' => Kind::OpenEnumeration,
                        _ => Kind::OpenFacet,
                    }
                }
                b'"' => Kind::Quoted(self.quoted(offset).await?),
                b'^' => {
                    self.advance();
                    if self.peek().await? != Some(b'^') {
                        return Err(ReadError::Syntax {
                            expected: "datatype marker ^^",
                            offset,
                        });
                    }
                    self.advance();
                    Kind::DatatypeMarker
                }
                b'<' => {
                    self.advance();
                    let value = self.take_until(offset, |byte| byte == b'>').await?;
                    if self.peek().await? != Some(b'>') {
                        return Err(ReadError::Syntax {
                            expected: "closing IRI bracket",
                            offset,
                        });
                    }
                    self.advance();
                    Kind::FullIri(value)
                }
                byte if delimiter(byte) => {
                    return Err(ReadError::Syntax {
                        expected: "header token",
                        offset,
                    });
                }
                _ => Kind::Word(self.take_until(offset, delimiter).await?),
            };
            return Ok(Some(Token { kind, offset }));
        }
        Ok(None)
    }

    /// Consume a comma after optional whitespace and comments, leaving any
    /// other token unread for a following raw operand capture.
    pub async fn skip_comma(&mut self) -> Result<bool, ReadError> {
        while let Some(byte) = self.peek().await? {
            match byte {
                b' ' | b'\t' | b'\r' | b'\n' => self.advance(),
                b'#' => {
                    let offset = self.offset;
                    self.take_until(offset, |byte| matches!(byte, b'\r' | b'\n'))
                        .await?;
                }
                b',' => {
                    self.advance();
                    return Ok(true);
                }
                _ => return Ok(false),
            }
        }
        Ok(false)
    }

    pub async fn literal_suffix(&mut self) -> Result<Option<Token>, ReadError> {
        if matches!(self.peek().await?, Some(b'@' | b'^')) {
            self.next().await
        } else {
            Ok(None)
        }
    }

    async fn quoted(&mut self, offset: usize) -> Result<String, ReadError> {
        self.advance();
        let mut payload = Vec::new();
        let start = self.offset;
        let mut escaped = false;
        while let Some(byte) = self.peek().await? {
            if !escaped && byte == b'"' {
                self.advance();
                return String::from_utf8(payload).map_err(|_| ReadError::Utf8 { offset });
            }
            if self.offset - start == self.limit {
                return Err(ReadError::TokenLimit {
                    limit: self.limit,
                    offset,
                });
            }
            if escaped {
                if !is_quoted_escape(char::from(byte)) {
                    return Err(ReadError::Syntax {
                        expected: "escaped quotation mark or backslash",
                        offset: self.offset - 1,
                    });
                }
                payload.push(byte);
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else {
                payload.push(byte);
            }
            self.advance();
        }
        Err(ReadError::Syntax {
            expected: "closing quotation mark",
            offset,
        })
    }

    async fn peek(&mut self) -> Result<Option<u8>, ReadError> {
        if self.eof {
            return Ok(None);
        }
        let byte = self
            .source
            .fill_buf()
            .await
            .map_err(ReadError::Io)?
            .first()
            .copied();
        self.eof = byte.is_none();
        Ok(byte)
    }

    fn advance(&mut self) {
        self.source.consume(1);
        self.offset += 1;
    }

    async fn take_until(
        &mut self,
        offset: usize,
        stop: impl Fn(u8) -> bool,
    ) -> Result<String, ReadError> {
        let mut token = Vec::new();
        while !self.eof {
            let buffer = self.source.fill_buf().await.map_err(ReadError::Io)?;
            if buffer.is_empty() {
                self.eof = true;
                break;
            }
            let run = buffer
                .iter()
                .position(|&byte| stop(byte))
                .unwrap_or(buffer.len());
            if run > self.limit - token.len() {
                return Err(ReadError::TokenLimit {
                    limit: self.limit,
                    offset,
                });
            }
            token.extend_from_slice(&buffer[..run]);
            let stopped = run < buffer.len();
            self.source.consume(run);
            self.offset += run;
            if stopped {
                break;
            }
        }
        String::from_utf8(token).map_err(|_| ReadError::Utf8 { offset })
    }

    /// Consume a run of whitespace bytes from the buffered input.
    async fn skip_whitespace(&mut self) -> Result<(), ReadError> {
        while !self.eof {
            let buffer = self.source.fill_buf().await.map_err(ReadError::Io)?;
            if buffer.is_empty() {
                self.eof = true;
                break;
            }
            let run = buffer
                .iter()
                .position(|&byte| !matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
                .unwrap_or(buffer.len());
            let stopped = run < buffer.len();
            self.source.consume(run);
            self.offset += run;
            if stopped {
                break;
            }
        }
        Ok(())
    }
}

fn delimiter(byte: u8) -> bool {
    matches!(
        byte,
        b' ' | b'\t'
            | b'\r'
            | b'\n'
            | b'#'
            | b'<'
            | b'>'
            | b'"'
            | b'('
            | b')'
            | b'['
            | b']'
            | b'{'
            | b'}'
            | b','
            | b'^'
    )
}
