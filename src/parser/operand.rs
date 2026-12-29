use iri_rfc3987::Iri;
use owl_structural_model::{BlankNodeId, Cardinality, ClassExpression, Individual};

use super::{Kind, Parser, Token, reserved};
use rdf_winnow::owl::OwlNumberKind;

use crate::prefixes::AbbreviatedIri;
use crate::{Name, NameRole, ParseError, ReportedName};

impl<'a, F: FnMut(Name<'_>, NameRole) -> Option<Iri<String>>> Parser<'a, F> {
    pub(crate) fn enumeration(&mut self) -> Result<ClassExpression, ParseError> {
        let mut individuals = Vec::new();
        loop {
            individuals.push(self.individual()?);
            let next = self.take();
            match next.kind {
                Kind::Comma => {}
                Kind::CloseEnumeration => {
                    return ClassExpression::object_one_of(individuals)
                        .map_err(ParseError::Structure);
                }
                _ => {
                    return Err(ParseError::Syntax {
                        expected: "comma or closing brace",
                        offset: next.offset,
                    });
                }
            }
        }
    }

    pub(crate) fn individual(&mut self) -> Result<Individual, ParseError> {
        let token = self.take();
        match token.kind {
            Kind::Blank(label) => {
                let scope = self.blank_scope.ok_or(ParseError::Unsupported {
                    offset: token.offset,
                })?;
                self.check_iri_len(scope.as_str(), token.offset)?;
                self.charge(
                    scope.as_str().len().saturating_add(label.len()),
                    token.offset,
                )?;
                BlankNodeId::try_new(scope.clone(), label.to_owned())
                    .map(Individual::anonymous)
                    .map_err(|_| ParseError::Syntax {
                        expected: "anonymous individual label",
                        offset: token.offset,
                    })
            }
            kind if kind.is_name() => self
                .resolve(token, NameRole::NamedIndividual)
                .map(Individual::named),
            _ => Err(ParseError::Syntax {
                expected: "named individual",
                offset: token.offset,
            }),
        }
    }

    pub(crate) fn cardinality(&mut self) -> Result<Cardinality, ParseError> {
        let token = self.take();
        if let Kind::Number(digits, OwlNumberKind::Integer) = token.kind
            && (digits == "0" || !digits.starts_with(['0', '+', '-']))
        {
            self.charge(digits.len(), token.offset)?;
            return Cardinality::try_new(digits).map_err(ParseError::Structure);
        }
        Err(ParseError::Syntax {
            expected: "nonnegative integer",
            offset: token.offset,
        })
    }

    pub(crate) fn resolve(
        &mut self,
        token: Token<'a>,
        role: NameRole,
    ) -> Result<Iri<String>, ParseError> {
        self.try_resolve(token, role)?
            .ok_or_else(|| ParseError::Unresolved {
                name: Self::reported(token),
                role,
                offset: token.offset,
            })
    }

    /// The name of `token` for an error. The document reader adds its prefixes.
    #[cold]
    pub(crate) fn reported(token: Token<'_>) -> Box<ReportedName> {
        Box::new(match token.kind {
            Kind::Full(iri) => ReportedName::Iri(iri.into()),
            Kind::Prefixed { text, colon } => {
                let name = AbbreviatedIri::lexed(text, colon);
                match name.and_then(|name| Some(name.standard()?.iri(name.local()))) {
                    Some(iri) => ReportedName::Iri(iri),
                    None => ReportedName::Written(text.to_owned()),
                }
            }
            Kind::Word(text) => ReportedName::Written(text.to_owned()),
            _ => unreachable!("only a name can be unresolved"),
        })
    }

    /// The IRI of a name, or `None` if the resolver has none in this role.
    pub(crate) fn try_resolve(
        &mut self,
        token: Token<'a>,
        role: NameRole,
    ) -> Result<Option<Iri<String>>, ParseError> {
        let offset = token.offset;
        match token.kind {
            Kind::Full(iri) => self.resolve_iri(iri, role, offset),
            Kind::Word(word) if reserved(word) => Err(ParseError::KeywordAsName {
                keyword: word.to_owned(),
                offset,
            }),
            Kind::Word(word) => self.resolve_name(Name::Short(word), role, offset),
            Kind::Prefixed { text, colon } => {
                let name = AbbreviatedIri::lexed(text, colon).ok_or(ParseError::Syntax {
                    expected: "Manchester entity name",
                    offset,
                })?;
                match name.standard() {
                    Some(standard) => {
                        self.resolve_iri(standard.iri(name.local()).borrow(), role, offset)
                    }
                    None => self.resolve_name(Name::Short(text), role, offset),
                }
            }
            _ => Err(ParseError::Syntax {
                expected: "Manchester entity name",
                offset,
            }),
        }
    }

    /// Resolve a built-in IRI, such as a datatype keyword's.
    pub(crate) fn resolve_full(
        &mut self,
        value: &str,
        role: NameRole,
        offset: usize,
    ) -> Result<Iri<String>, ParseError> {
        let iri = Iri::parse(value).expect("built-in IRIs are absolute");
        self.resolve_iri(iri, role, offset)?
            .ok_or_else(|| ParseError::Unresolved {
                name: Box::new(ReportedName::Iri(iri.into())),
                role,
                offset,
            })
    }

    /// Resolve a full IRI the lexer validated; the resolver must confirm it
    /// unchanged.
    fn resolve_iri(
        &mut self,
        iri: Iri<&str>,
        role: NameRole,
        offset: usize,
    ) -> Result<Option<Iri<String>>, ParseError> {
        let value = iri.as_str();
        self.check_iri_len(value, offset)?;
        let claimed = self.resolve_name(Name::Full(iri), role, offset)?;
        if claimed
            .as_ref()
            .is_some_and(|claimed| claimed.as_str() != value)
        {
            return Err(ParseError::ResolutionMismatch { offset });
        }
        Ok(claimed)
    }

    fn resolve_name(
        &mut self,
        name: Name<'_>,
        role: NameRole,
        offset: usize,
    ) -> Result<Option<Iri<String>>, ParseError> {
        let Some(iri) = (self.resolve)(name, role) else {
            return Ok(None);
        };
        self.check_iri_len(iri.as_str(), offset)?;
        self.charge(iri.as_str().len(), offset)?;
        Ok(Some(iri))
    }

    pub(crate) fn check_iri_len(&self, value: &str, offset: usize) -> Result<(), ParseError> {
        if value.len() > self.limits.iri_bytes.get() {
            return Err(ParseError::IriLimit {
                limit: self.limits.iri_bytes.get(),
                offset,
            });
        }
        Ok(())
    }
}
