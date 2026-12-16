use iri_rfc3987::Iri;

use crate::{Limits, MAX_DEPTH, Name, NameRole, ParseError};

pub(crate) struct Parser<'a, F> {
    pub(crate) input: &'a str,
    pub(crate) cursor: usize,
    pub(crate) limits: Limits,
    pub(crate) blank_scope: Option<&'a Iri<String>>,
    pub(crate) resolve: F,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind<'a> {
    Open,
    Close,
    OpenEnumeration,
    CloseEnumeration,
    Comma,
    Full(&'a str),
    Word(&'a str),
    End,
}

#[derive(Clone, Copy)]
pub(crate) struct Token<'a> {
    pub(crate) kind: Kind<'a>,
    pub(crate) offset: usize,
    pub(crate) end: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrimaryForm {
    Any,
    Restriction,
}

#[derive(Clone, Copy)]
pub(crate) enum Restriction {
    Some,
    Only,
    Min,
    Max,
    Exactly,
    HasSelf,
    HasValue,
}

impl<'a, F: FnMut(Name<'_>, NameRole) -> Option<Iri<String>>> Parser<'a, F> {
    pub(crate) fn new(
        input: &'a str,
        limits: Limits,
        blank_scope: Option<&'a Iri<String>>,
        resolve: F,
    ) -> Result<Self, ParseError> {
        if input.len() > limits.input_bytes.get() {
            return Err(ParseError::InputLimit {
                limit: limits.input_bytes.get(),
            });
        }
        if limits.depth > MAX_DEPTH {
            return Err(ParseError::InvalidDepth);
        }
        Ok(Self {
            input,
            cursor: 0,
            limits,
            blank_scope,
            resolve,
        })
    }

    pub(crate) fn require_end(&self, expected: &'static str) -> Result<(), ParseError> {
        let trailing = self.peek()?;
        if trailing.kind != Kind::End {
            return Err(ParseError::Syntax {
                expected,
                offset: trailing.offset,
            });
        }
        Ok(())
    }
}
