//! The parser's view of a buffered token.

use iri_rfc3987::Iri;
use rdf_winnow::owl::OwlNumberKind;

/// What a token is, borrowing its text from a [`super::TokenBuffer`].
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind<'a> {
    Open,
    Close,
    OpenEnumeration,
    CloseEnumeration,
    OpenFacet,
    CloseFacet,
    Comma,
    DatatypeMarker,
    /// `<`, `<=`, `>` or `>=` inside a datatype restriction.
    Facet(&'static str),
    Full(Iri<&'a str>),
    /// A name without a colon: a keyword or a simple IRI.
    Word(&'a str),
    /// `prefix:local` as written, with the byte index of its colon; the
    /// lexer validated both parts.
    Prefixed {
        text: &'a str,
        colon: usize,
    },
    /// A blank node label, without `_:`.
    Blank(&'a str),
    /// A quoted string's value, escapes removed.
    Quoted(&'a str),
    /// A language tag, without `@`.
    Language(&'a str),
    Number(&'a str, OwlNumberKind),
    End,
}

/// A token and where it starts in the source.
#[derive(Clone, Copy)]
pub(crate) struct Token<'a> {
    pub(crate) kind: Kind<'a>,
    pub(crate) offset: usize,
    /// The index of the token after this one.
    pub(crate) next: usize,
}

impl Kind<'_> {
    /// Whether this token can name an entity.
    pub(crate) fn is_name(&self) -> bool {
        matches!(self, Self::Full(_) | Self::Word(_) | Self::Prefixed { .. })
    }
}
