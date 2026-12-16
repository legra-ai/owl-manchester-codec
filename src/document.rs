use std::{collections::BTreeMap, fmt, io, num::NonZeroUsize};

use iri_rfc3987::Iri;
use owl_structural_model::OntologyId;
use rdf_winnow::pn::is_pn_chars_base;
use tokio::io::AsyncRead;

use crate::{frame_keyword, reserved, standard_prefix, valid_name, valid_short};

mod lexer;
use lexer::{Kind, Lexer, Token};

/// Resource bounds for the Manchester document reader.
///
/// The same byte limit applies to comments, token payloads, and expanded IRIs.
#[derive(Clone, Copy, Debug)]
pub struct DocumentLimits {
    pub token_bytes: NonZeroUsize,
    pub prefixes: usize,
}

/// One pull-based event from a Manchester document.
///
/// Consumers must receive `End` before accepting the entire input. Earlier
/// events can precede a later error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentEvent {
    Prefix {
        name: String,
        namespace: Iri<String>,
    },
    Ontology(OntologyId),
    Import(Iri<String>),
    End,
}

/// Manchester syntax, support, resource, or source failure.
#[derive(Debug)]
pub enum ReadError {
    Io(io::Error),
    Syntax {
        expected: &'static str,
        offset: usize,
    },
    Unsupported {
        keyword: String,
        offset: usize,
    },
    Utf8 {
        offset: usize,
    },
    TokenLimit {
        limit: usize,
        offset: usize,
    },
    PrefixLimit {
        limit: usize,
        offset: usize,
    },
    PrefixDeclaration {
        offset: usize,
    },
    UnknownPrefix {
        name: String,
        offset: usize,
    },
    Stopped,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "Manchester input failed: {error}"),
            Self::Syntax { expected, offset } => write!(f, "expected {expected} at byte {offset}"),
            Self::Unsupported { keyword, offset } => {
                write!(
                    f,
                    "unsupported Manchester production {keyword:?} at byte {offset}"
                )
            }
            Self::Utf8 { offset } => write!(f, "invalid UTF-8 in token at byte {offset}"),
            Self::TokenLimit { limit, offset } => {
                write!(
                    f,
                    "token or expanded IRI at byte {offset} exceeds {limit} bytes"
                )
            }
            Self::PrefixLimit { limit, offset } => {
                write!(
                    f,
                    "prefix at byte {offset} exceeds the {limit}-declaration limit"
                )
            }
            Self::PrefixDeclaration { offset } => {
                write!(
                    f,
                    "invalid, duplicate, or conflicting prefix declaration at byte {offset}"
                )
            }
            Self::UnknownPrefix { name, offset } => {
                write!(f, "undeclared prefix {name:?} at byte {offset}")
            }
            Self::Stopped => f.write_str("reader stopped after a failed or cancelled event"),
        }
    }
}

impl std::error::Error for ReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

#[derive(PartialEq, Eq)]
enum Stage {
    Prefixes,
    Imports,
    Done,
}

/// Tokio pull reader for Manchester prefixes, ontology identity, and imports.
///
/// The reader uses fixed read-ahead and bounded token and prefix storage. It
/// leaves import resolution to the caller and returns a typed error at an
/// ontology annotation or frame. An in-flight call that is dropped may have
/// consumed input, so later calls refuse to resume.
pub struct ManchesterReader<R> {
    lexer: Lexer<R>,
    limits: DocumentLimits,
    prefixes: BTreeMap<String, Iri<String>>,
    lookahead: Option<Token>,
    stage: Stage,
    stopped: bool,
}

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    pub const READ_AHEAD_BYTES: usize = 8192;

    pub fn new(source: R, limits: DocumentLimits) -> Self {
        Self {
            lexer: Lexer::new(source, Self::READ_AHEAD_BYTES, limits.token_bytes.get()),
            limits,
            prefixes: BTreeMap::new(),
            lookahead: None,
            stage: Stage::Prefixes,
            stopped: false,
        }
    }

    pub async fn next_event(&mut self) -> Result<Option<DocumentEvent>, ReadError> {
        if self.stopped {
            return Err(ReadError::Stopped);
        }
        if self.stage == Stage::Done {
            return Ok(None);
        }
        self.stopped = true;
        let event = self.event().await?;
        self.stopped = false;
        Ok(Some(event))
    }

    async fn event(&mut self) -> Result<DocumentEvent, ReadError> {
        let token = match self.lookahead.take() {
            Some(token) => Some(token),
            None => self.lexer.next().await?,
        };
        let Some(Token {
            kind: Kind::Word(keyword),
            offset,
        }) = token
        else {
            if token.is_none() && self.stage == Stage::Imports {
                self.stage = Stage::Done;
                return Ok(DocumentEvent::End);
            }
            return Err(ReadError::Syntax {
                expected: if self.stage == Stage::Prefixes {
                    "Prefix: or Ontology:"
                } else {
                    "Import: or end of document"
                },
                offset: token.map_or_else(|| self.lexer.offset(), |token| token.offset),
            });
        };
        match (keyword.as_str(), &self.stage) {
            ("Prefix:", Stage::Prefixes) => self.prefix().await,
            ("Ontology:", Stage::Prefixes) => self.ontology().await,
            ("Import:", Stage::Imports) => {
                let token = self.required("import IRI").await?;
                Ok(DocumentEvent::Import(self.resolve_iri(token)?))
            }
            (keyword_text, Stage::Imports) if ontology_body(keyword_text) => {
                Err(ReadError::Unsupported { keyword, offset })
            }
            (_, Stage::Prefixes) => Err(ReadError::Syntax {
                expected: "Prefix: or Ontology:",
                offset,
            }),
            _ => Err(ReadError::Syntax {
                expected: "Import: or end of document",
                offset,
            }),
        }
    }

    async fn required(&mut self, expected: &'static str) -> Result<Token, ReadError> {
        self.lexer.next().await?.ok_or_else(|| ReadError::Syntax {
            expected,
            offset: self.lexer.offset(),
        })
    }

    async fn prefix(&mut self) -> Result<DocumentEvent, ReadError> {
        let token = self.required("prefix name").await?;
        let offset = token.offset;
        let Kind::Word(word) = token.kind else {
            return Err(ReadError::PrefixDeclaration { offset });
        };
        let Some(name) = word.strip_suffix(':') else {
            return Err(ReadError::PrefixDeclaration { offset });
        };
        if (!name.is_empty()
            && (reserved(name) || frame_keyword(name) || !valid_name(name, is_pn_chars_base)))
            || self.prefixes.contains_key(name)
        {
            return Err(ReadError::PrefixDeclaration { offset });
        }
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
        if standard_prefix(name).is_some_and(|fixed| fixed != namespace.as_str()) {
            return Err(ReadError::PrefixDeclaration { offset });
        }
        let name = name.to_owned();
        self.prefixes.insert(name.clone(), namespace.clone());
        Ok(DocumentEvent::Prefix { name, namespace })
    }

    async fn ontology(&mut self) -> Result<DocumentEvent, ReadError> {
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

    async fn optional_iri(&mut self) -> Result<Option<Iri<String>>, ReadError> {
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

    fn resolve_iri(&self, token: Token) -> Result<Iri<String>, ReadError> {
        let offset = token.offset;
        match token.kind {
            Kind::FullIri(value) => self.full_iri(value, offset),
            Kind::Word(word) if !reserved(&word) && valid_short(&word) => {
                let (prefix, local) = word.split_once(':').unwrap_or(("", &word));
                let namespace = standard_prefix(prefix)
                    .or_else(|| self.prefixes.get(prefix).map(Iri::as_str))
                    .ok_or_else(|| ReadError::UnknownPrefix {
                        name: prefix.to_owned(),
                        offset,
                    })?;
                let length = namespace.len().saturating_add(local.len());
                let limit = self.limits.token_bytes.get();
                if length > limit {
                    return Err(ReadError::TokenLimit { limit, offset });
                }
                let mut full = String::with_capacity(length);
                full.push_str(namespace);
                full.push_str(local);
                self.full_iri(full, offset)
            }
            _ => Err(ReadError::Syntax {
                expected: "Manchester IRI",
                offset,
            }),
        }
    }

    fn full_iri(&self, value: String, offset: usize) -> Result<Iri<String>, ReadError> {
        Iri::parse_owned(value).map_err(|_| ReadError::Syntax {
            expected: "absolute RFC 3987 IRI",
            offset,
        })
    }
}

fn ontology_body(word: &str) -> bool {
    matches!(
        word,
        "Annotations:"
            | "Datatype:"
            | "Class:"
            | "ObjectProperty:"
            | "DataProperty:"
            | "AnnotationProperty:"
            | "Individual:"
            | "EquivalentClasses:"
            | "DisjointClasses:"
            | "EquivalentProperties:"
            | "DisjointProperties:"
            | "SameIndividual:"
            | "DifferentIndividuals:"
    )
}
