//! One Manchester lexeme read from a partial byte window.

use iri_rfc3987::Iri;
use rdf_winnow::owl::{
    ManchesterPunctuation, OwlName, OwlNumber, QuotedString, full_iri, manchester_number,
    manchester_punctuation, owl_name, quoted_string,
};
use rdf_winnow::{Input, RdfResult, blank_node_label, lang_tag};
use winnow::error::{ErrMode, StrContext};
use winnow::stream::{Stream, StreamIsPartial};

use crate::ParseError;

/// A token as lexed, borrowing from the input window.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Lexeme<'a> {
    Punctuation(ManchesterPunctuation),
    Full(Iri<&'a str>),
    Quoted(QuotedString<'a>),
    Language(&'a str),
    Number(OwlNumber<'a>),
    Name(OwlName<'a>),
    Blank(&'a str),
}

/// Why no lexeme was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LexFailure {
    /// The window ends inside the token; more input is needed.
    Incomplete,
    /// The bytes are not a Manchester token; names what was expected.
    Invalid(&'static str),
    /// The token's bytes are not UTF-8.
    Utf8,
    /// A backslash, `at` bytes into the token, before a character that is not
    /// escaped in a string.
    Escape { character: char, at: usize },
    /// A character, `at` bytes into the token, that has to be written with `%`.
    IriCharacter { character: char, at: usize },
}

impl LexFailure {
    /// The failure that `why` finds, if this one only says what was expected.
    fn explained(self, why: impl FnOnce() -> Option<Self>) -> Self {
        match self {
            Self::Invalid(_) => why().unwrap_or(self),
            _ => self,
        }
    }

    /// The bytes of the token before the place that is refused.
    pub(crate) const fn at(self) -> usize {
        match self {
            Self::Escape { at, .. } | Self::IriCharacter { at, .. } => at,
            Self::Incomplete | Self::Invalid(_) | Self::Utf8 => 0,
        }
    }

    /// The error of an expression in which the token starts at `offset`.
    pub(crate) fn in_expression(self, offset: usize) -> ParseError {
        match self {
            Self::Invalid(expected) => ParseError::Syntax { expected, offset },
            Self::Incomplete | Self::Utf8 => ParseError::Syntax {
                expected: "Manchester token",
                offset,
            },
            Self::Escape { character, at } => ParseError::StringEscape {
                character,
                offset: offset + at,
            },
            Self::IriCharacter { character, at } => ParseError::IriCharacter {
                character,
                offset: offset + at,
            },
        }
    }
}

impl<'a> Lexeme<'a> {
    /// Read the lexeme at the start of `input`, which holds no leading
    /// whitespace. With `facets`, `<` and `>` are facet comparators, as
    /// inside a datatype restriction; elsewhere `<` opens a full IRI.
    pub(crate) fn read(input: &mut Input<'a>, facets: bool) -> Result<Self, LexFailure> {
        let window: &'a [u8] = **input;
        let (Some(&first), second) = (window.first(), window.get(1).copied()) else {
            return Err(if input.is_partial() {
                LexFailure::Incomplete
            } else {
                LexFailure::Invalid("Manchester token")
            });
        };
        match first {
            b'"' => Self::attempt(quoted_string(input), "closing quotation mark")
                .map(Self::Quoted)
                .map_err(|failure| {
                    failure.explained(|| LexFailure::in_string(window, input.is_partial()))
                }),
            b'<' if !facets => Self::attempt(full_iri(input), "absolute RFC 3987 IRI")
                .map(Self::Full)
                .map_err(|failure| failure.explained(|| LexFailure::in_full_iri(window))),
            b'@' => Self::language(input),
            b',' | b'(' | b')' | b'{' | b'}' | b'[' | b']' | b'^' | b'<' | b'>' => {
                Self::attempt(manchester_punctuation(input), "datatype marker ^^")
                    .map(Self::Punctuation)
            }
            b'_' if second == Some(b':') => {
                let label = Self::attempt(blank_node_label(input), "anonymous individual label")?;
                Self::bounded(input, "anonymous individual label")?;
                let label = core::str::from_utf8(label).expect("a blank label scan is UTF-8");
                Ok(Self::Blank(label))
            }
            b'+' | b'-' | b'.' | b'0'..=b'9' => Self::number_or_name(input),
            _ => Self::name(input),
        }
    }

    /// A number when one ends at a delimiter, else a name (`1st`).
    fn number_or_name(input: &mut Input<'a>) -> Result<Self, LexFailure> {
        let start = input.checkpoint();
        match manchester_number(input) {
            Ok(number) => match Self::bounded(input, "number") {
                Ok(()) => return Ok(Self::Number(number)),
                Err(LexFailure::Incomplete) => return Err(LexFailure::Incomplete),
                Err(_) => input.reset(&start),
            },
            Err(ErrMode::Incomplete(_)) => return Err(LexFailure::Incomplete),
            _ => input.reset(&start),
        }
        Self::name(input)
    }

    fn name(input: &mut Input<'a>) -> Result<Self, LexFailure> {
        let name = Self::attempt(owl_name(input), "Manchester IRI")?;
        Self::bounded(input, "Manchester IRI")?;
        Ok(Self::Name(name))
    }

    fn language(input: &mut Input<'a>) -> Result<Self, LexFailure> {
        let tag = Self::attempt(lang_tag(input), "BCP 47 language tag")?;
        if tag.direction.is_some() {
            return Err(LexFailure::Invalid("BCP 47 language tag"));
        }
        Self::bounded(input, "BCP 47 language tag")?;
        let tag = core::str::from_utf8(tag.tag).expect("language tags are ASCII");
        Ok(Self::Language(tag))
    }

    /// A word-like token must be followed by a delimiter or the end.
    fn bounded(input: &Input<'a>, expected: &'static str) -> Result<(), LexFailure> {
        let window: &[u8] = input;
        match window.first() {
            Some(&byte) if ManchesterPunctuation::is_delimiter(byte) => Ok(()),
            Some(&byte) if !byte.is_ascii() => Err(Self::unexpected_scalar(input, expected)),
            Some(_) => Err(LexFailure::Invalid(expected)),
            None if input.is_partial() => Err(LexFailure::Incomplete),
            None => Ok(()),
        }
    }

    /// Why the scalar at the start of `input` does not end a token.
    fn unexpected_scalar(input: &Input<'a>, expected: &'static str) -> LexFailure {
        let window: &[u8] = input;
        match core::str::from_utf8(&window[..window.len().min(4)]) {
            Err(error) if error.valid_up_to() == 0 => match error.error_len() {
                Some(_) => LexFailure::Utf8,
                // The rest of the scalar decides.
                None if input.is_partial() => LexFailure::Incomplete,
                None => LexFailure::Utf8,
            },
            _ => LexFailure::Invalid(expected),
        }
    }

    pub(crate) fn attempt<T>(
        result: RdfResult<T>,
        expected: &'static str,
    ) -> Result<T, LexFailure> {
        result.map_err(|error| match error {
            ErrMode::Incomplete(_) => LexFailure::Incomplete,
            ErrMode::Backtrack(error) | ErrMode::Cut(error) => {
                let utf8 = error.context().any(|context| {
                    matches!(context, StrContext::Label(label) if label.ends_with("_utf8"))
                });
                if utf8 {
                    LexFailure::Utf8
                } else {
                    LexFailure::Invalid(expected)
                }
            }
        })
    }
}
