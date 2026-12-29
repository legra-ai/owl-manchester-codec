//! The document lexer: Manchester tokens read by [`rdf_winnow`] from the
//! document bytes.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_structural_model::CommentTrack;
use rdf_structural_model::DocumentPosition;
use rdf_winnow::Input;
use rdf_winnow::owl::{ManchesterPunctuation, OwlName, OwlNumberKind, owl_comment};
use tokio::io::AsyncRead;

use super::ReadError;
use crate::tokens::{LexFailure, Lexeme, TokenBuffer};

mod buffers;
mod end_scan;
mod operand;
mod places;
mod skim;
mod source;
mod word;

pub(super) use buffers::LexerBuffers;
pub(super) use operand::Operand;
use places::Mark;
pub(super) use skim::{Skimmed, Sought};
use source::Source;
pub(super) use word::{Word, WordForm};

pub(super) enum Kind {
    FullIri(Iri<String>),
    Word(Word),
    Quoted(String),
    Number(String, OwlNumberKind),
    Language(String),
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
    source: Source<R>,
    /// Tokens of the class or data-range operand read last.
    pub(super) operand: TokenBuffer,
}

impl Kind {
    /// The header token for `lexeme`, if it is one.
    fn of(lexeme: Lexeme<'_>) -> Option<Self> {
        Some(match lexeme {
            Lexeme::Full(iri) => Self::FullIri(iri.to_owned()),
            Lexeme::Name(OwlName::Bare(word)) => Self::Word(Word::bare(word)),
            Lexeme::Name(OwlName::Prefixed(name)) => Self::Word(Word::prefixed(name)),
            Lexeme::Quoted(quoted) => Self::Quoted(quoted.value().into_owned()),
            Lexeme::Number(number) => Self::Number(number.lexical().to_owned(), number.kind()),
            Lexeme::Language(tag) => Self::Language(tag.to_owned()),
            Lexeme::Punctuation(punctuation) => match punctuation {
                ManchesterPunctuation::Comma => Self::Comma,
                ManchesterPunctuation::OpenParen => Self::OpenGroup,
                ManchesterPunctuation::OpenBrace => Self::OpenEnumeration,
                ManchesterPunctuation::OpenBracket => Self::OpenFacet,
                ManchesterPunctuation::DatatypeMarker => Self::DatatypeMarker,
                _ => return None,
            },
            Lexeme::Blank(label) => Self::Word(Word::blank(label)),
        })
    }
}

impl<R: AsyncRead + Unpin> Lexer<R> {
    pub fn offset(&self) -> usize {
        self.source.offset()
    }

    /// The position of `offset`, which an error reports.
    pub fn position(&self, offset: usize) -> DocumentPosition {
        self.source.position(offset)
    }

    pub const fn comments(&self) -> &CommentTrack {
        &self.source.comments
    }

    pub const fn comments_mut(&mut self) -> &mut CommentTrack {
        &mut self.source.comments
    }

    /// Where the event read last starts.
    pub fn event_position(&mut self) -> DocumentPosition {
        self.source.event_position()
    }

    /// The next token starts an event.
    pub const fn start_event_at_next(&mut self) {
        self.source.places.start_event_at_next();
    }

    /// The last event starts here, at the end of the document.
    pub fn start_event_at_end(&mut self) {
        let offset = self.source.offset();
        self.source.places.mark(Mark::Event, offset);
    }

    /// The token read last is the keyword of a clause, with which an event
    /// starts.
    pub fn start_clause(&mut self) {
        self.source.places.start_clause();
    }

    /// A list item starts here. Returns the offset.
    pub fn start_item(&mut self) -> usize {
        let offset = self.source.offset();
        self.source.places.mark(Mark::Item, offset);
        offset
    }

    /// The token read last starts a list item or a declaration.
    pub fn start_item_at_token(&mut self) {
        self.source.places.start_item_at_token();
    }

    pub async fn next(&mut self) -> Result<Option<Token>, ReadError> {
        if self.skip_to_buffered_token().is_none() && self.skip_blank().await?.is_none() {
            return Ok(None);
        }
        let offset = self.source.offset();
        self.source.places.mark(Mark::Token, offset);
        self.source.places.start_token(offset);
        let mut read = |input: &mut Input<'_>| Lexeme::read(input, false).map(Kind::of);
        let kind = match self.source.lex_buffered(&mut read) {
            None => self.source.lex(read).await?,
            Some(kind) => kind?,
        };
        let kind = kind
            .map_err(|failure| Self::failure(failure, "header token", offset))?
            .ok_or(ReadError::Syntax {
                expected: "header token",
                offset,
            })?;
        self.source.comments.token();
        Ok(Some(Token { kind, offset }))
    }

    /// The error for a failed lexeme at `offset`.
    fn failure(failure: LexFailure, expected: &'static str, offset: usize) -> ReadError {
        match failure {
            LexFailure::Utf8 => ReadError::Utf8 { offset },
            LexFailure::Invalid(expected) => ReadError::Syntax { expected, offset },
            LexFailure::Incomplete => ReadError::Syntax { expected, offset },
            LexFailure::Escape { character, at } => ReadError::StringEscape {
                character,
                offset: offset + at,
            },
            LexFailure::IriCharacter { character, at } => ReadError::IriCharacter {
                character,
                offset: offset + at,
            },
        }
    }

    /// Skip whitespace in the buffer. Returns the first byte of a token,
    /// unread, or `None` where [`Self::skip_blank`] has to go on. A future for
    /// every token costs more than this check.
    #[inline]
    fn skip_to_buffered_token(&mut self) -> Option<u8> {
        let next = self.source.skip_buffered_whitespace();
        next.filter(|byte| *byte != b'#')
    }

    /// Skip whitespace and comments. Returns the next byte, unread.
    async fn skip_blank(&mut self) -> Result<Option<u8>, ReadError> {
        loop {
            let next = self.source.skip_whitespace().await?;
            if next != Some(b'#') {
                return Ok(next);
            }
            self.skip_comment().await?;
        }
    }

    /// Skip the comment that starts here.
    async fn skip_comment(&mut self) -> Result<(), ReadError> {
        let offset = self.source.offset();
        self.source.places.mark(Mark::Comment, offset);
        let is_kept = self.source.comments.is_capturing();
        // Only the first position counts when none is kept, and it takes
        // time to find.
        let first = self.source.comments.seen().first();
        let position = first
            .filter(|_| !is_kept)
            .unwrap_or_else(|| self.source.comment_position());
        // bounded: a comment is limited like a token.
        let mut kept = String::new();
        self.source
            .lex(|input| {
                let text = Lexeme::attempt(owl_comment(input), "comment")?;
                if is_kept {
                    kept.push_str(text);
                }
                Ok(())
            })
            .await?
            .map_err(|failure| Self::failure(failure, "comment", offset))?;
        self.source.comments.comment(&kept, position);
        let exceeded = self.source.comments.exceeded().map(NonZeroUsize::get);
        exceeded.map_or(Ok(()), |limit| {
            Err(ReadError::CommentLimit { limit, offset })
        })
    }

    /// Consume a comma after optional whitespace and comments, leaving any
    /// other token unread.
    pub async fn skip_comma(&mut self) -> Result<bool, ReadError> {
        let next = match self.skip_to_buffered_token() {
            None => self.skip_blank().await?,
            next => next,
        };
        if next != Some(b',') {
            return Ok(false);
        }
        self.source.comments.token();
        self.source.consume(1);
        Ok(true)
    }

    /// Consume the closing parenthesis of a group.
    pub async fn close_group(&mut self) -> Result<(), ReadError> {
        let next = self.skip_blank().await?;
        let offset = self.source.offset();
        self.source.places.mark(Mark::Token, offset);
        if next != Some(b')') {
            return Err(ReadError::Syntax {
                expected: "closing parenthesis",
                offset,
            });
        }
        self.source.comments.token();
        self.source.consume(1);
        Ok(())
    }

    /// Whether whitespace or a comment follows directly.
    pub async fn at_blank(&mut self) -> Result<bool, ReadError> {
        let next = self.source.peek().await?;
        Ok(matches!(next, Some(b' ' | b'\t' | b'\r' | b'\n' | b'#')))
    }

    /// A `^^` or language tag directly after a literal.
    pub async fn literal_suffix(&mut self) -> Result<Option<Token>, ReadError> {
        if matches!(self.source.peek().await?, Some(b'@' | b'^')) {
            self.next().await
        } else {
            Ok(None)
        }
    }
}
