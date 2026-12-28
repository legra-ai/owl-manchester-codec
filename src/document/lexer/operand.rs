//! Reading one class or data-range operand into the lexer's
//! [`TokenBuffer`](crate::tokens::TokenBuffer), for the expression parser.

use rdf_winnow::Input;
use rdf_winnow::owl::{ManchesterPunctuation, OwlName};
use tokio::io::AsyncRead;

use super::{Kind, Lexer, Token, Word, WordForm};
use crate::tokens::{FacetScope, LexFailure, Lexeme};
use crate::{ParseError, ReadError};

/// One operand: its tokens are in [`Lexer::operand`].
pub(in crate::document) struct Operand {
    /// Document offset of the operand. Parser offsets are relative to it.
    pub offset: usize,
    /// Bytes from the operand's start to its end.
    pub span: usize,
    pub boundary: Option<Token>,
    pub has_operand: bool,
}

/// How an operand starts.
pub(in crate::document) struct FirstTokens {
    start: usize,
    /// The brackets that close those that are open. One byte per source byte
    /// of the operand at most.
    closers: Vec<ManchesterPunctuation>,
    has_operand: bool,
}

/// Longer than every Manchester section keyword.
const KEYWORD_BYTES: usize = 32;

/// What one lexeme does to the operand being read.
enum Step {
    Keep,
    Open(ManchesterPunctuation),
    Close(ManchesterPunctuation),
    Keyword(Word),
}

impl<R: AsyncRead + Unpin> Lexer<R> {
    /// An operand of at most `limit` bytes starts here. Its first tokens can
    /// be read one by one, and given to [`Self::keep`].
    #[inline]
    pub(in crate::document) fn start_operand(&mut self, limit: usize) -> FirstTokens {
        self.operand.clear();
        let start = self.source.offset();
        self.source.places.start_operand(start, limit);
        FirstTokens {
            start,
            closers: Vec::new(),
            has_operand: false,
        }
    }

    pub(in crate::document) fn end_operand(&mut self) {
        self.source.places.end_operand();
    }

    /// Read tokens up to a comma or a keyword outside any brackets, or the
    /// end of input. Each token is lexed and validated once, here.
    ///
    /// `first` is what was read of the operand already.
    pub(in crate::document) async fn class_operand(
        &mut self,
        first: FirstTokens,
        limit: usize,
        is_keyword: impl Fn(&str) -> bool,
    ) -> Result<Operand, ReadError> {
        let FirstTokens {
            start,
            mut closers,
            mut has_operand,
        } = first;
        let mut facets = FacetScope::default();
        let boundary = loop {
            let next = match self.skip_to_buffered_token() {
                None => self.skip_blank().await?,
                next => next,
            };
            let offset = self.source.offset();
            Self::check_span(offset - start, limit, start)?;
            let Some(byte) = next else {
                if !closers.is_empty() {
                    return Err(ReadError::Syntax {
                        expected: "closing class operand delimiter",
                        offset,
                    });
                }
                break None;
            };
            // This is a comma, a keyword or a part of the operand.
            self.source.places.start_token(offset);
            self.source.comments.token();
            if byte == b',' && closers.is_empty() {
                self.source.consume(1);
                break Some(Token {
                    kind: Kind::Comma,
                    offset,
                });
            }
            let at_top = closers.is_empty();
            let tokens = &mut self.operand;
            let mut read = |input: &mut Input<'_>| {
                let lexeme = Lexeme::read(input, facets.active())?;
                facets.follow(&lexeme);
                Ok(match lexeme {
                    Lexeme::Name(name) if at_top && Self::is_section_keyword(name, &is_keyword) => {
                        Step::Keyword(match name {
                            OwlName::Bare(word) => Word::bare(word),
                            OwlName::Prefixed(name) => Word::prefixed(name),
                        })
                    }
                    lexeme => {
                        tokens.push(lexeme, offset - start);
                        Self::step(lexeme)
                    }
                })
            };
            let step = match self.source.lex_buffered(&mut read) {
                None => self.source.lex(read).await?,
                Some(step) => step?,
            };
            let step = step.map_err(|failure| Self::operand_failure(failure, offset, start))?;
            match step {
                Step::Keyword(word) => {
                    break Some(Token {
                        kind: Kind::Word(word),
                        offset,
                    });
                }
                Step::Open(closer) => closers.push(closer),
                Step::Close(closer) => {
                    if closers.pop() != Some(closer) {
                        return Err(ReadError::Syntax {
                            expected: "matching class operand delimiter",
                            offset,
                        });
                    }
                }
                Step::Keep => {}
            }
            has_operand = true;
        };
        self.source.places.end_operand();
        if let Some(token) = &boundary {
            self.source.places.mark_boundary(token.offset);
        }
        let span = boundary
            .as_ref()
            .map_or(self.source.offset(), |token| token.offset)
            - start;
        Self::check_span(span, limit, start)?;
        Ok(Operand {
            offset: start,
            span,
            boundary,
            has_operand,
        })
    }

    /// The operand starts with `first`, the tokens that were read after
    /// [`Self::start_operand`]. They start a class expression.
    pub(in crate::document) fn keep(&mut self, first: &[Token]) -> FirstTokens {
        use ManchesterPunctuation::{CloseBrace, CloseParen, OpenBrace, OpenParen};
        self.operand.clear();
        // bounded: at most one bracket per token of `first`.
        let mut closers = Vec::new();
        for token in first {
            let offset = token.offset - first[0].offset;
            let (opened, closer) = match &token.kind {
                Kind::FullIri(iri) => {
                    self.operand.push(Lexeme::Full(iri.borrow()), offset);
                    continue;
                }
                Kind::Word(word) => {
                    let colon = match word.form() {
                        WordForm::Prefixed(colon) => Some(colon),
                        WordForm::Bare | WordForm::Blank => None,
                    };
                    self.operand.push_name(word, colon, offset);
                    continue;
                }
                Kind::OpenGroup => (OpenParen, CloseParen),
                Kind::OpenEnumeration => (OpenBrace, CloseBrace),
                _ => unreachable!("a class expression starts with a name, a word or a bracket"),
            };
            self.operand.push(Lexeme::Punctuation(opened), offset);
            closers.push(closer);
        }
        FirstTokens {
            start: first[0].offset,
            closers,
            has_operand: true,
        }
    }

    /// Whether `name` is a section keyword: every keyword is `Word:`.
    fn is_section_keyword(name: OwlName<'_>, is_keyword: &impl Fn(&str) -> bool) -> bool {
        let OwlName::Prefixed(name) = name else {
            return false;
        };
        let mut spelled = [0_u8; KEYWORD_BYTES];
        let prefix = name.prefix().as_bytes();
        if !name.is_namespace() || prefix.len() >= KEYWORD_BYTES {
            return false;
        }
        spelled[..prefix.len()].copy_from_slice(prefix);
        spelled[prefix.len()] = b':';
        core::str::from_utf8(&spelled[..=prefix.len()]).is_ok_and(is_keyword)
    }

    fn step(lexeme: Lexeme<'_>) -> Step {
        let Lexeme::Punctuation(punctuation) = lexeme else {
            return Step::Keep;
        };
        match punctuation {
            ManchesterPunctuation::OpenParen => Step::Open(ManchesterPunctuation::CloseParen),
            ManchesterPunctuation::OpenBrace => Step::Open(ManchesterPunctuation::CloseBrace),
            ManchesterPunctuation::OpenBracket => Step::Open(ManchesterPunctuation::CloseBracket),
            closer @ (ManchesterPunctuation::CloseParen
            | ManchesterPunctuation::CloseBrace
            | ManchesterPunctuation::CloseBracket) => Step::Close(closer),
            _ => Step::Keep,
        }
    }

    fn check_span(span: usize, limit: usize, start: usize) -> Result<(), ReadError> {
        if span > limit {
            return Err(ReadError::ClassExpression {
                offset: start,
                error: ParseError::InputLimit { limit },
            });
        }
        Ok(())
    }

    fn operand_failure(failure: LexFailure, offset: usize, start: usize) -> ReadError {
        match failure {
            LexFailure::Utf8 => ReadError::Utf8 { offset },
            LexFailure::Invalid(expected) => Self::operand_syntax(expected, offset, start),
            LexFailure::Incomplete => Self::operand_syntax("Manchester token", offset, start),
        }
    }

    fn operand_syntax(expected: &'static str, offset: usize, start: usize) -> ReadError {
        ReadError::ClassExpression {
            offset: start,
            error: ParseError::Syntax {
                expected,
                offset: offset - start,
            },
        }
    }
}
