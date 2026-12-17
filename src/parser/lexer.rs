use iri_rfc3987::Iri;

use super::Parser;
use crate::tokens::{Kind, Token};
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

    /// Take the next token when it is the bare `keyword`.
    pub(crate) fn word(&mut self, keyword: &str) -> Result<bool, ParseError> {
        let token = self.peek()?;
        if token.kind == Kind::Word(keyword) {
            self.cursor = token.next;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub(crate) fn take(&mut self) -> Result<Token<'a>, ParseError> {
        let token = self.peek()?;
        self.cursor = token.next;
        Ok(token)
    }

    pub(crate) fn peek(&self) -> Result<Token<'a>, ParseError> {
        Ok(self.tokens.get(self.cursor, self.end_offset))
    }
}
