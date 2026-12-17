//! Lexing a complete editor field into a [`TokenBuffer`].

use rdf_winnow::Input;
use rdf_winnow::owl::{ManchesterPunctuation, owl_comment};
use winnow::Partial;
use winnow::stream::{Offset, Stream, StreamIsPartial};

use super::{LexFailure, Lexeme, TokenBuffer};
use crate::ParseError;

/// Where `<` and `>` are facet comparators: inside `[` … `]`, except right
/// after `^^`, where `<` opens a literal's datatype IRI.
#[derive(Default)]
pub(crate) struct FacetScope {
    open: usize,
    after_marker: bool,
}

impl FacetScope {
    pub(crate) fn active(&self) -> bool {
        self.open > 0 && !self.after_marker
    }

    /// Track brackets and datatype markers, given the lexeme just read.
    pub(crate) fn follow(&mut self, lexeme: &Lexeme<'_>) {
        self.after_marker = false;
        match lexeme {
            Lexeme::Punctuation(ManchesterPunctuation::OpenBracket) => self.open += 1,
            Lexeme::Punctuation(ManchesterPunctuation::CloseBracket) => {
                self.open = self.open.saturating_sub(1);
            }
            Lexeme::Punctuation(ManchesterPunctuation::DatatypeMarker) => self.after_marker = true,
            _ => {}
        }
    }
}

impl TokenBuffer {
    /// Lex all of `source`, which is complete, replacing the buffer.
    pub(crate) fn lex_text(&mut self, source: &str) -> Result<(), ParseError> {
        self.clear();
        let mut input: Input<'_> = Partial::new(source.as_bytes());
        let _ = input.complete();
        let start = input.checkpoint();
        let mut facets = FacetScope::default();
        loop {
            Self::skip_blank(&mut input, &start)?;
            if input.eof_offset() == 0 {
                return Ok(());
            }
            let offset = input.offset_from(&start);
            let lexeme = Lexeme::read(&mut input, facets.active()).map_err(|failure| {
                ParseError::Syntax {
                    expected: match failure {
                        LexFailure::Invalid(expected) => expected,
                        LexFailure::Incomplete | LexFailure::Utf8 => "Manchester token",
                    },
                    offset,
                }
            })?;
            facets.follow(&lexeme);
            self.push(lexeme, offset);
        }
    }

    /// Skip whitespace and comments of complete input.
    fn skip_blank<'a>(
        input: &mut Input<'a>,
        origin: &<Input<'a> as Stream>::Checkpoint,
    ) -> Result<(), ParseError> {
        loop {
            let window: &[u8] = input;
            let blank = window
                .iter()
                .take_while(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
                .count();
            input.next_slice(blank);
            if input.first() != Some(&b'#') {
                return Ok(());
            }
            let offset = input.offset_from(origin);
            owl_comment(input).map_err(|_| ParseError::Syntax {
                expected: "UTF-8 comment",
                offset,
            })?;
        }
    }
}
