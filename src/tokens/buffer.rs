//! [`TokenBuffer`]: lexed tokens in one text arena.

use iri_rfc3987::Iri;
use rdf_winnow::owl::{ManchesterPunctuation, OwlName, OwlNumberKind};

use super::{Kind, Lexeme, Token};

/// One buffered token: its kind and the arena range of its text.
#[derive(Clone, Copy)]
struct Record {
    kind: RecordKind,
    start: usize,
    end: usize,
    offset: usize,
}

#[derive(Clone, Copy)]
enum RecordKind {
    Punctuation(ManchesterPunctuation),
    /// Index into [`TokenBuffer::iris`].
    Full(usize),
    Word,
    /// Arena position of the colon.
    Prefixed(usize),
    Blank,
    Quoted,
    Language,
    Number(OwlNumberKind),
}

/// Tokens of one bounded operand or editor field. Text lives in one arena
/// string and full IRIs keep the parse their lexer did, so the parser reads
/// every token without lexing or validating it again. Reused across operands.
#[derive(Default)]
pub(crate) struct TokenBuffer {
    text: String,
    iris: Vec<Iri<String>>,
    records: Vec<Record>,
}

impl TokenBuffer {
    pub(crate) fn clear(&mut self) {
        self.text.clear();
        self.iris.clear();
        self.records.clear();
    }

    /// Empty the buffer and keep room for an ordinary operand only.
    pub(crate) fn release(&mut self) {
        self.clear();
        self.text.shrink_to(1024);
        self.iris.shrink_to(8);
        self.records.shrink_to(32);
    }

    /// Append `lexeme`, which starts at source `offset`.
    pub(crate) fn push(&mut self, lexeme: Lexeme<'_>, offset: usize) {
        let start = self.text.len();
        let kind = match lexeme {
            Lexeme::Punctuation(punctuation) => RecordKind::Punctuation(punctuation),
            Lexeme::Full(iri) => {
                self.iris.push(iri.to_owned());
                RecordKind::Full(self.iris.len() - 1)
            }
            Lexeme::Quoted(quoted) => {
                self.text.push_str(&quoted.value());
                RecordKind::Quoted
            }
            Lexeme::Language(tag) => {
                self.text.push_str(tag);
                RecordKind::Language
            }
            Lexeme::Number(number) => {
                self.text.push_str(number.lexical());
                RecordKind::Number(number.kind())
            }
            Lexeme::Name(OwlName::Bare(word)) => {
                self.text.push_str(word);
                RecordKind::Word
            }
            Lexeme::Name(OwlName::Prefixed(name)) => {
                self.text.push_str(name.prefix());
                let colon = self.text.len();
                self.text.push(':');
                self.text.push_str(name.local());
                RecordKind::Prefixed(colon)
            }
            Lexeme::Blank(label) => {
                self.text.push_str(label);
                RecordKind::Blank
            }
        };
        self.records.push(Record {
            kind,
            start,
            end: self.text.len(),
            offset,
        });
    }

    /// Append a name that was lexed before, with the index of its colon.
    pub(crate) fn push_name(&mut self, name: &str, colon: Option<usize>, offset: usize) {
        let start = self.text.len();
        self.text.push_str(name);
        self.records.push(Record {
            kind: colon.map_or(RecordKind::Word, |colon| {
                RecordKind::Prefixed(start + colon)
            }),
            start,
            end: self.text.len(),
            offset,
        });
    }

    /// The number of tokens.
    pub(crate) const fn len(&self) -> usize {
        self.records.len()
    }

    /// The token at `index`, or an end token at `end_offset`.
    pub(crate) fn get(&self, index: usize, end_offset: usize) -> Token<'_> {
        let Some(record) = self.records.get(index) else {
            return Token {
                kind: Kind::End,
                offset: end_offset,
                next: index,
            };
        };
        Token {
            kind: self.kind(record),
            offset: record.offset,
            next: index + 1,
        }
    }

    fn kind(&self, record: &Record) -> Kind<'_> {
        let text = &self.text[record.start..record.end];
        match record.kind {
            RecordKind::Punctuation(punctuation) => Self::punctuation(punctuation),
            RecordKind::Full(index) => Kind::Full(self.iris[index].borrow()),
            RecordKind::Word => Kind::Word(text),
            RecordKind::Prefixed(colon) => Kind::Prefixed {
                text,
                colon: colon - record.start,
            },
            RecordKind::Blank => Kind::Blank(text),
            RecordKind::Quoted => Kind::Quoted(text),
            RecordKind::Language => Kind::Language(text),
            RecordKind::Number(kind) => Kind::Number(text, kind),
        }
    }

    fn punctuation(punctuation: ManchesterPunctuation) -> Kind<'static> {
        match punctuation {
            ManchesterPunctuation::Comma => Kind::Comma,
            ManchesterPunctuation::OpenParen => Kind::Open,
            ManchesterPunctuation::CloseParen => Kind::Close,
            ManchesterPunctuation::OpenBrace => Kind::OpenEnumeration,
            ManchesterPunctuation::CloseBrace => Kind::CloseEnumeration,
            ManchesterPunctuation::OpenBracket => Kind::OpenFacet,
            ManchesterPunctuation::CloseBracket => Kind::CloseFacet,
            ManchesterPunctuation::DatatypeMarker => Kind::DatatypeMarker,
            other => Kind::Facet(other.as_str()),
        }
    }
}
