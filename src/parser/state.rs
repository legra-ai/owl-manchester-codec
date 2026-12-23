use iri_rfc3987::Iri;

use crate::event_budget::{EventBudget, Exceeded};
use crate::tokens::Kind;
use crate::tokens::TokenBuffer;
use crate::{Limits, Name, NameRole, ParseError};

pub(crate) struct Parser<'a, F> {
    pub(crate) tokens: &'a TokenBuffer,
    /// Index of the next token.
    pub(crate) cursor: usize,
    /// Source offset reported for the end of input.
    pub(crate) end_offset: usize,
    pub(crate) limits: Limits,
    pub(crate) blank_scope: Option<&'a Iri<String>>,
    pub(crate) resolve: F,
    /// What the expression may still hold.
    pub(crate) budget: &'a mut EventBudget,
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
    /// A parser over tokens lexed from `source_bytes` bytes of input that
    /// [`Limits::admit`] accepted.
    pub(crate) fn new(
        tokens: &'a TokenBuffer,
        source_bytes: usize,
        limits: Limits,
        blank_scope: Option<&'a Iri<String>>,
        resolve: F,
        budget: &'a mut EventBudget,
    ) -> Self {
        Self {
            tokens,
            cursor: 0,
            end_offset: source_bytes,
            limits,
            blank_scope,
            resolve,
            budget,
        }
    }

    /// Count a part of the expression at `offset` with `text` bytes of its
    /// own.
    pub(crate) fn charge(&mut self, text: usize, offset: usize) -> Result<(), ParseError> {
        self.budget
            .charge(text)
            .map_err(|Exceeded { limit }| ParseError::ExpandedLimit { limit, offset })
    }

    pub(crate) fn require_end(&self, expected: &'static str) -> Result<(), ParseError> {
        let trailing = self.peek()?;
        if !matches!(trailing.kind, Kind::End) {
            return Err(ParseError::Syntax {
                expected,
                offset: trailing.offset,
            });
        }
        Ok(())
    }
}
