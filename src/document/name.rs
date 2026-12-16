use std::collections::BTreeMap;

use iri_rfc3987::Iri;
use owl_structural_model::OntologyId;
use rdf_winnow::pn::is_pn_chars_base;
use tokio::io::AsyncRead;

use super::{DocumentEvent, Kind, ManchesterReader, ReadError, Stage, Token, ontology_body};
use crate::{
    Name, data_range::datatype_keyword, frame_keyword, reserved, standard_prefix, valid_name,
    valid_short,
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

    pub(super) async fn ontology(&mut self) -> Result<DocumentEvent, ReadError> {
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

    pub(super) fn resolve_datatype(&self, token: Token) -> Result<Iri<String>, ReadError> {
        if let Kind::Word(word) = &token.kind
            && let Some(datatype) = datatype_keyword(word)
        {
            self.check_iri_limit(datatype.as_str().len(), token.offset)?;
            self.full_iri(datatype.as_str().to_owned(), token.offset)
        } else {
            self.resolve_iri(token)
        }
    }

    pub(super) fn resolve_iri(&self, token: Token) -> Result<Iri<String>, ReadError> {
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
                self.check_iri_limit(length, offset)?;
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

    pub(super) fn check_iri_limit(&self, length: usize, offset: usize) -> Result<(), ReadError> {
        let limit = self.limits.token_bytes.get();
        if length > limit {
            return Err(ReadError::TokenLimit { limit, offset });
        }
        Ok(())
    }

    pub(super) fn full_iri(&self, value: String, offset: usize) -> Result<Iri<String>, ReadError> {
        Iri::parse_owned(value).map_err(|_| ReadError::Syntax {
            expected: "absolute RFC 3987 IRI",
            offset,
        })
    }
}

pub(super) fn resolve_document_name(
    prefixes: &BTreeMap<String, Iri<String>>,
    name: Name<'_>,
) -> Option<Iri<String>> {
    match name {
        Name::Full(iri) => Some(iri.into()),
        Name::Short(short) => {
            let (prefix, local) = short.split_once(':').unwrap_or(("", short));
            let namespace =
                standard_prefix(prefix).or_else(|| prefixes.get(prefix).map(Iri::as_str))?;
            let mut value = String::with_capacity(namespace.len() + local.len());
            value.push_str(namespace);
            value.push_str(local);
            Iri::parse_owned(value).ok()
        }
    }
}
