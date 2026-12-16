use tokio::io::AsyncRead;

use super::{Kind, Lexer, Token, delimiter};
use crate::{ParseError, ReadError};

pub(in crate::document) struct Operand {
    pub source: String,
    pub offset: usize,
    pub boundary: Option<Token>,
    pub has_operand: bool,
}

struct Capture {
    bytes: Vec<u8>,
    offset: usize,
    limit: usize,
}

impl Capture {
    fn append(&mut self, bytes: &[u8]) -> Result<(), ReadError> {
        if bytes.len() > self.limit - self.bytes.len() {
            return Err(ReadError::ClassExpression {
                offset: self.offset,
                error: ParseError::InputLimit { limit: self.limit },
            });
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }
}

impl<R: AsyncRead + Unpin> Lexer<R> {
    pub(in crate::document) async fn class_operand(
        &mut self,
        limit: usize,
        is_keyword: impl Fn(&str) -> bool,
    ) -> Result<Operand, ReadError> {
        let mut capture = Capture {
            bytes: Vec::new(),
            offset: self.offset,
            limit,
        };
        let mut closers = Vec::new();
        let mut datatype_iri = false;
        let mut has_operand = false;
        let boundary = loop {
            let Some(byte) = self.peek().await? else {
                if !closers.is_empty() {
                    return Err(ReadError::Syntax {
                        expected: "closing class operand delimiter",
                        offset: self.offset,
                    });
                }
                break None;
            };
            let offset = self.offset;
            match byte {
                b',' if closers.is_empty() => {
                    self.advance();
                    break Some(Token {
                        kind: Kind::Comma,
                        offset,
                    });
                }
                b' ' | b'\t' | b'\r' | b'\n' => {
                    capture.append(&[byte])?;
                    self.advance();
                    continue;
                }
                b'#' => {
                    let comment = self
                        .take_until(offset, |ch| matches!(ch, b'\n' | b'\r'))
                        .await?;
                    capture.append(comment.as_bytes())?;
                    continue;
                }
                b'^' => {
                    // A typed facet value may contain a full datatype IRI.
                    datatype_iri = true;
                    has_operand = true;
                    capture.append(&[byte])?;
                    self.advance();
                    continue;
                }
                b'"' => self.capture_delimited(&mut capture, b'"', true).await?,
                b'<' if datatype_iri || closers.last() != Some(&b']') => {
                    self.capture_delimited(&mut capture, b'>', false).await?;
                }
                b'<' | b'>' => {
                    capture.append(&[byte])?;
                    self.advance();
                    if self.peek().await? == Some(b'=') {
                        capture.append(b"=")?;
                        self.advance();
                    }
                }
                b'(' | b'{' | b'[' => {
                    capture.append(&[byte])?;
                    closers.push(match byte {
                        b'(' => b')',
                        b'{' => b'}',
                        _ => b']',
                    });
                    self.advance();
                }
                b')' | b'}' | b']' => {
                    if closers.pop() != Some(byte) {
                        return Err(ReadError::Syntax {
                            expected: "matching class operand delimiter",
                            offset,
                        });
                    }
                    capture.append(&[byte])?;
                    self.advance();
                }
                ch if delimiter(ch) => {
                    capture.append(&[byte])?;
                    self.advance();
                }
                _ => {
                    let word = self.take_until(offset, delimiter).await?;
                    if closers.is_empty() && is_keyword(&word) {
                        break Some(Token {
                            kind: Kind::Word(word),
                            offset,
                        });
                    }
                    capture.append(word.as_bytes())?;
                }
            }
            datatype_iri = false;
            has_operand = true;
        };
        let offset = capture.offset;
        let source = String::from_utf8(capture.bytes).map_err(|_| ReadError::Utf8 { offset })?;
        Ok(Operand {
            source,
            offset,
            boundary,
            has_operand,
        })
    }

    async fn capture_delimited(
        &mut self,
        capture: &mut Capture,
        delimiter: u8,
        escaped_string: bool,
    ) -> Result<(), ReadError> {
        let offset = self.offset;
        let opening = if escaped_string { b'"' } else { b'<' };
        capture.append(&[opening])?;
        self.advance();
        let start = self.offset;
        let mut escaped = false;
        while let Some(byte) = self.peek().await? {
            if byte == delimiter && !escaped {
                capture.append(&[byte])?;
                self.advance();
                return Ok(());
            }
            if self.offset - start == self.limit {
                return Err(ReadError::TokenLimit {
                    limit: self.limit,
                    offset,
                });
            }
            capture.append(&[byte])?;
            self.advance();
            escaped = escaped_string && !escaped && byte == b'\\';
        }
        Err(ReadError::Syntax {
            expected: if escaped_string {
                "closing quotation mark"
            } else {
                "closing IRI bracket"
            },
            offset,
        })
    }
}
