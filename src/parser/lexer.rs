use iri_rfc3987::Iri;

use super::{Kind, Parser, Token};
use crate::{Name, NameRole, ParseError};

impl<'a, F: FnMut(Name<'_>, NameRole) -> Option<Iri<String>>> Parser<'a, F> {
    pub(crate) fn descend(&self, depth: usize, offset: usize) -> Result<usize, ParseError> {
        if depth == self.limits.depth {
            return Err(ParseError::DepthLimit {
                limit: self.limits.depth,
                offset,
            });
        }
        Ok(depth + 1)
    }

    pub(crate) fn word(&mut self, keyword: &str) -> Result<bool, ParseError> {
        let token = self.peek()?;
        if token.kind == Kind::Word(keyword) {
            self.cursor = token.end;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub(crate) fn take(&mut self) -> Result<Token<'a>, ParseError> {
        let token = self.peek()?;
        self.cursor = token.end;
        Ok(token)
    }

    pub(crate) fn skip_space(&self) -> usize {
        let input = self.input;
        let mut offset = self.cursor;
        loop {
            offset += input.as_bytes()[offset..]
                .iter()
                .take_while(|&&b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
                .count();
            if input.as_bytes().get(offset) != Some(&b'#') {
                break;
            }
            offset += input.as_bytes()[offset..]
                .iter()
                .take_while(|&&b| !matches!(b, b'\r' | b'\n'))
                .count();
        }
        offset
    }

    pub(crate) fn peek(&self) -> Result<Token<'a>, ParseError> {
        let input = self.input;
        let offset = self.skip_space();
        let (kind, end) = match input.as_bytes().get(offset) {
            None => (Kind::End, offset),
            Some(b'(') => (Kind::Open, offset + 1),
            Some(b')') => (Kind::Close, offset + 1),
            Some(b'{') => (Kind::OpenEnumeration, offset + 1),
            Some(b'}') => (Kind::CloseEnumeration, offset + 1),
            Some(b',') => (Kind::Comma, offset + 1),
            Some(b'<') => {
                let tail = &input[offset + 1..];
                let close = tail.find('>').ok_or(ParseError::Syntax {
                    expected: "closing IRI bracket",
                    offset,
                })?;
                (Kind::Full(&tail[..close]), offset + close + 2)
            }
            Some(b'[' | b']' | b'>' | b'"') => {
                return Err(ParseError::Unsupported { offset });
            }
            Some(_) => {
                let len = input.as_bytes()[offset..]
                    .iter()
                    .take_while(|&&b| {
                        !matches!(
                            b,
                            b' ' | b'\t'
                                | b'\r'
                                | b'\n'
                                | b'#'
                                | b'('
                                | b')'
                                | b'<'
                                | b'>'
                                | b'{'
                                | b'}'
                                | b'['
                                | b']'
                                | b','
                                | b'"'
                        )
                    })
                    .count();
                (Kind::Word(&input[offset..offset + len]), offset + len)
            }
        };
        Ok(Token { kind, offset, end })
    }
}
