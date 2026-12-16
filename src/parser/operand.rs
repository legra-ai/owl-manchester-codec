use iri_rfc3987::Iri;
use owl_structural_model::{BlankNodeId, Cardinality, ClassExpression, Individual};

use super::{Kind, Parser, Token, reserved};
use crate::prefixes::{AbbreviatedIri, LOCAL_GRAMMAR};
use crate::{Name, NameRole, ParseError};

impl<'a, F: FnMut(Name<'_>, NameRole) -> Option<Iri<String>>> Parser<'a, F> {
    pub(crate) fn enumeration(&mut self) -> Result<ClassExpression, ParseError> {
        let mut individuals = Vec::new();
        loop {
            individuals.push(self.individual()?);
            let next = self.take()?;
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
        let token = self.take()?;
        match token.kind {
            Kind::Word(name) if name.starts_with("_:") => {
                let scope = self.blank_scope.ok_or(ParseError::Unsupported {
                    offset: token.offset,
                })?;
                let invalid_label = ParseError::Syntax {
                    expected: "anonymous individual label",
                    offset: token.offset,
                };
                let label = &name[2..];
                if LOCAL_GRAMMAR.validate(label).is_err() {
                    return Err(invalid_label);
                }
                self.check_iri_len(scope.as_str(), token.offset)?;
                BlankNodeId::try_new(scope.clone(), label.to_owned())
                    .map(Individual::anonymous)
                    .map_err(|_| invalid_label)
            }
            Kind::Full(_) | Kind::Word(_) => self
                .resolve(token, NameRole::NamedIndividual)
                .map(Individual::named),
            _ => Err(ParseError::Syntax {
                expected: "named individual",
                offset: token.offset,
            }),
        }
    }

    pub(crate) fn cardinality(&mut self) -> Result<Cardinality, ParseError> {
        let token = self.take()?;
        if let Kind::Word(digits) = token.kind
            && (digits == "0" || !digits.starts_with('0'))
            && digits.bytes().all(|byte| byte.is_ascii_digit())
        {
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
        let offset = token.offset;
        match token.kind {
            Kind::Full(value) => self.resolve_full(value, role, offset),
            Kind::Word(word) if reserved(word) => Err(ParseError::Unsupported { offset }),
            Kind::Word(word) if let Some(name) = AbbreviatedIri::parse(word) => {
                if let Some(standard) = name.standard() {
                    self.resolve_full(&standard.expand(name.local()), role, offset)
                } else {
                    self.resolve_name(Name::Short(word), role, offset)
                }
            }
            _ => Err(ParseError::Syntax {
                expected: "Manchester entity name",
                offset,
            }),
        }
    }

    pub(crate) fn resolve_full(
        &mut self,
        value: &str,
        role: NameRole,
        offset: usize,
    ) -> Result<Iri<String>, ParseError> {
        self.check_iri_len(value, offset)?;
        let iri = Iri::parse(value).map_err(|_| ParseError::Syntax {
            expected: "absolute RFC 3987 IRI",
            offset,
        })?;
        let claimed = self.resolve_name(Name::Full(iri), role, offset)?;
        if claimed.as_str() != value {
            return Err(ParseError::ResolutionMismatch { offset });
        }
        Ok(claimed)
    }

    pub(crate) fn resolve_name(
        &mut self,
        name: Name<'_>,
        role: NameRole,
        offset: usize,
    ) -> Result<Iri<String>, ParseError> {
        let iri = (self.resolve)(name, role).ok_or(ParseError::Unresolved { role, offset })?;
        self.check_iri_len(iri.as_str(), offset)?;
        Ok(iri)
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
