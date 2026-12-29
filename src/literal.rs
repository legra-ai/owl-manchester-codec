use iri_rfc3987::Iri;
use owl_structural_model::{OwlDatatype, OwlLiteral};
use rdf_structural_model::{LanguageTag, RDF_PLAIN_LITERAL};
use rdf_winnow::owl::OwlNumberKind;

use crate::{Kind, Name, NameRole, ParseError, Parser};

impl<F: FnMut(Name<'_>, NameRole) -> Option<Iri<String>>> Parser<'_, F> {
    pub(crate) fn literal(&mut self) -> Result<OwlLiteral, ParseError> {
        let token = self.take();
        if let Kind::Quoted(lexical) | Kind::Number(lexical, _) = token.kind {
            self.charge(lexical.len(), token.offset)?;
        }
        let literal = match token.kind {
            Kind::Quoted(lexical) => self.quoted_literal(lexical)?,
            Kind::Number(lexical, kind) => NumberLiteral::new(lexical, kind).literal(),
            Kind::Word(word) if let Some(boolean) = BooleanLiteral::of(word) => {
                self.charge(word.len(), token.offset)?;
                boolean.literal()
            }
            _ => {
                return Err(ParseError::Syntax {
                    expected: "literal",
                    offset: token.offset,
                });
            }
        };
        self.check_iri_len(literal.metadata().datatype().as_str(), token.offset)?;
        Ok(literal)
    }

    fn quoted_literal(&mut self, lexical: &str) -> Result<OwlLiteral, ParseError> {
        let suffix = self.peek();
        match suffix.kind {
            Kind::DatatypeMarker => {
                self.cursor = suffix.next;
                let token = self.take();
                let datatype = self.datatype(token)?;
                if datatype.as_str() == RDF_PLAIN_LITERAL {
                    return Ok(OwlLiteral::from_plain_literal(lexical));
                }
                OwlLiteral::typed(lexical.to_owned(), datatype).map_err(|_| ParseError::Syntax {
                    expected: "datatype without language or direction facets",
                    offset: token.offset,
                })
            }
            Kind::Language(tag) => {
                self.cursor = suffix.next;
                let language =
                    LanguageTag::try_new(tag.to_owned()).map_err(|_| ParseError::Syntax {
                        expected: "BCP 47 language tag",
                        offset: suffix.offset,
                    })?;
                Ok(OwlLiteral::language_tagged(lexical.to_owned(), language))
            }
            _ => Ok(OwlLiteral::string(lexical.to_owned())),
        }
    }
}

/// `true` or `false` without quotes, where a literal can stand.
///
/// The W3C grammar has no such literal, so by the grammar this is a name in
/// the default namespace. But the OWL API writes booleans this way, and the
/// name would change the ontology without notice.
#[derive(Clone, Copy)]
pub(crate) struct BooleanLiteral {
    lexical: &'static str,
}

impl BooleanLiteral {
    pub(crate) fn of(word: &str) -> Option<Self> {
        let lexical = ["true", "false"].into_iter().find(|it| *it == word)?;
        Some(Self { lexical })
    }

    pub(crate) const fn lexical(self) -> &'static str {
        self.lexical
    }

    /// The literal with the datatype `xsd:boolean`.
    pub(crate) fn literal(self) -> OwlLiteral {
        let iri = Iri::parse(OwlDatatype::Boolean.as_str())
            .expect("built-in OWL datatype IRI is valid")
            .into();
        OwlLiteral::typed(self.lexical.to_owned(), iri)
            .expect("the boolean datatype has no language facets")
    }
}

/// A Manchester numeric literal as the lexer read it.
pub(crate) struct NumberLiteral<'a> {
    lexical: &'a str,
    kind: OwlNumberKind,
}

impl<'a> NumberLiteral<'a> {
    pub(crate) fn new(lexical: &'a str, kind: OwlNumberKind) -> Self {
        Self { lexical, kind }
    }

    fn datatype(&self) -> OwlDatatype {
        match self.kind {
            OwlNumberKind::Integer => OwlDatatype::Integer,
            OwlNumberKind::Decimal => OwlDatatype::Decimal,
            OwlNumberKind::Float => OwlDatatype::Float,
        }
    }

    /// The typed literal with its built-in datatype.
    pub(crate) fn literal(&self) -> OwlLiteral {
        let iri = Iri::parse(self.datatype().as_str())
            .expect("built-in OWL datatype IRI is valid")
            .into();
        OwlLiteral::typed(self.lexical.to_owned(), iri)
            .expect("numeric datatype has no language facets")
    }
}
