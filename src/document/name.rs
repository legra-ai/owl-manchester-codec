use iri_namespace::ExpansionError;
use iri_rfc3987::Iri;
use owl_structural_model::OntologyId;
use tokio::io::AsyncRead;

use super::keyword::UnreadConstruct;
use super::lexer::WordForm;
use super::{DocumentEvent, Kind, ManchesterReader, ReadError, Stage, Token, ontology_body};
use crate::{
    Name, ReportedName,
    data_range::datatype_keyword,
    event_budget::Exceeded,
    prefixes::{AbbreviatedIri, DocumentPrefixes, StandardPrefix},
    reserved,
};

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    pub(super) async fn required(&mut self, expected: &'static str) -> Result<Token, ReadError> {
        self.lexer.next().await?.ok_or_else(|| ReadError::Syntax {
            expected,
            offset: self.lexer.offset(),
        })
    }

    pub(super) async fn prefix(&mut self) -> Result<DocumentEvent, ReadError> {
        let token = self.required("prefix name").await?;
        let offset = token.offset;
        self.lexer.start_item_at_token();
        let Kind::Word(word) = token.kind else {
            return Err(ReadError::PrefixDeclaration { offset });
        };
        let Some(name) = word.strip_suffix(':').filter(|name| !name.contains(':')) else {
            return Err(ReadError::PrefixDeclaration { offset });
        };
        if self.prefixes.len() == self.limits.prefixes {
            return Err(ReadError::PrefixLimit {
                limit: self.limits.prefixes,
                offset,
            });
        }
        let token = self.required("full namespace IRI").await?;
        let Kind::FullIri(value) = token.kind else {
            return Err(ReadError::Syntax {
                expected: "full namespace IRI",
                offset: token.offset,
            });
        };
        let namespace = self.full_iri(value, token.offset)?;
        if let Some(standard) = StandardPrefix::of(name)
            && standard.namespace() != namespace.as_str()
        {
            return Err(ReadError::StandardPrefix {
                name: name.to_owned(),
                namespace: Box::new(ReportedName::Iri(namespace)),
                standard: standard.namespace(),
                offset,
            });
        }
        self.prefixes
            .declare(name, namespace.clone())
            .map_err(|_| ReadError::PrefixDeclaration { offset })?;
        let name = name.to_owned();
        Ok(DocumentEvent::Prefix { name, namespace })
    }

    pub(super) async fn ontology(&mut self) -> Result<DocumentEvent, ReadError> {
        self.prefixes.bind_standard();
        let ontology = self.optional_iri().await?;
        let identity = match ontology {
            Some(ontology) => match self.optional_iri().await? {
                Some(version) => OntologyId::versioned(ontology, version),
                None => OntologyId::named(ontology),
            },
            None => OntologyId::anonymous(),
        };
        self.stage = Stage::Imports;
        Ok(DocumentEvent::Ontology(identity))
    }

    pub(super) async fn optional_iri(&mut self) -> Result<Option<Iri<String>>, ReadError> {
        let Some(token) = self.lexer.next().await? else {
            return Ok(None);
        };
        if let Kind::Word(word) = &token.kind
            && (matches!(word.as_str(), "Import:" | "Ontology:" | "Prefix:") || ontology_body(word))
        {
            self.lookahead = Some(token);
            return Ok(None);
        }
        self.resolve_iri(token).map(Some)
    }

    pub(super) fn resolve_datatype(&mut self, token: Token) -> Result<Iri<String>, ReadError> {
        if let Kind::Word(word) = &token.kind
            && let Some(datatype) = datatype_keyword(word)
        {
            self.check_iri_limit(datatype.as_str().len(), token.offset)?;
            self.charge(datatype.as_str().len(), token.offset)?;
            Ok(Iri::parse(datatype.as_str())
                .expect("built-in OWL datatype IRI is valid")
                .into())
        } else {
            self.resolve_iri(token)
        }
    }

    pub(super) fn resolve_iri(&mut self, token: Token) -> Result<Iri<String>, ReadError> {
        let offset = token.offset;
        match token.kind {
            Kind::FullIri(value) => {
                self.charge(value.as_str().len(), offset)?;
                self.full_iri(value, offset)
            }
            Kind::Word(word) if !reserved(&word) => {
                if let Some(error) = self.unread_construct(&word, offset) {
                    return Err(error);
                }
                let name = match word.form() {
                    WordForm::Bare => AbbreviatedIri::of_lexed(&word),
                    WordForm::Prefixed(colon) => AbbreviatedIri::lexed(&word, colon),
                    WordForm::Blank => None,
                };
                let name = name.ok_or(ReadError::Syntax {
                    expected: "Manchester IRI",
                    offset,
                })?;
                let iri = self.prefixes.expand(name).map_err(|error| match error {
                    ExpansionError::UnknownPrefix { prefix } => ReadError::UnknownPrefix {
                        name: prefix,
                        offset,
                    },
                    _ => ReadError::Syntax {
                        expected: "absolute RFC 3987 IRI",
                        offset,
                    },
                })?;
                self.check_iri_limit(iri.as_str().len(), offset)?;
                self.charge(iri.as_str().len(), offset)?;
                Ok(iri)
            }
            // One such as `Class:` cannot be meant as a name.
            Kind::Word(word) if !word.ends_with(':') => Err(ReadError::KeywordAsName {
                keyword: word.into_string(),
                offset,
            }),
            _ => Err(ReadError::Syntax {
                expected: "Manchester IRI",
                offset,
            }),
        }
    }

    /// The error for `word` at `offset` if it starts a construct that this
    /// crate does not read, or a prefix declaration after `Ontology:`.
    #[inline]
    pub(super) fn unread_construct(&self, word: &str, offset: usize) -> Option<ReadError> {
        let prefix = word.strip_suffix(':')?;
        if prefix == "Prefix" {
            return Some(ReadError::late_prefix(offset));
        }
        let construct = UnreadConstruct::of(prefix)?;
        Some(self.unread_keyword(construct.keyword(), offset))
    }

    #[cold]
    pub(super) fn unread_keyword(&self, keyword: &'static str, offset: usize) -> ReadError {
        let declared = self.prefixes.is_declared(&keyword[..keyword.len() - 1]);
        let keyword = keyword.to_owned();
        if declared {
            ReadError::AmbiguousKeyword { keyword, offset }
        } else {
            ReadError::Unsupported { keyword, offset }
        }
    }

    pub(super) fn unread_token(&self, token: &Token) -> Option<ReadError> {
        match &token.kind {
            Kind::Word(word) => self.unread_construct(word, token.offset),
            _ => None,
        }
    }

    /// Count a part of the event at `offset` with `text` bytes of its own.
    pub(super) fn charge(&mut self, text: usize, offset: usize) -> Result<(), ReadError> {
        self.event_budget
            .charge(text)
            .map_err(|Exceeded { limit }| ReadError::EventLimit { limit, offset })
    }

    pub(super) fn check_iri_limit(&self, length: usize, offset: usize) -> Result<(), ReadError> {
        let limit = self.limits.token_bytes.get();
        if length > limit {
            return Err(ReadError::TokenLimit { limit, offset });
        }
        Ok(())
    }

    /// A full IRI the lexer validated, within the token limit.
    pub(super) fn full_iri(
        &self,
        value: Iri<String>,
        offset: usize,
    ) -> Result<Iri<String>, ReadError> {
        self.check_iri_limit(value.as_str().len(), offset)?;
        Ok(value)
    }
}

pub(super) fn resolve_document_name(
    prefixes: &DocumentPrefixes,
    name: Name<'_>,
) -> Option<Iri<String>> {
    match name {
        Name::Full(iri) => Some(iri.into()),
        Name::Short(short) => prefixes.expand(AbbreviatedIri::of_lexed(short)?).ok(),
    }
}
