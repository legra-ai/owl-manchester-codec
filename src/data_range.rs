use iri_rfc3987::Iri;
use owl_structural_model::{ConstrainingFacet, DataRange, FacetRestriction, OwlDatatype};

use crate::event_budget::EventBudget;
use crate::tokens::TokenBuffer;
use crate::{Kind, Limits, Name, NameRole, ParseError, Parser, Token, reserved};

/// Parse one complete, bounded Manchester data range.
///
/// This accepts named datatypes and their Boolean combinations. The resolver
/// confirms the datatype role, including for full IRIs and the four fixed
/// datatype keywords. Literal enumerations and datatype restrictions are
/// represented structurally. Facet applicability and value checks belong
/// to OWL validation.
///
/// The input may come from an unknown sender: see
/// [`parse_class_expression`](crate::parse_class_expression) for the limits.
pub fn parse_data_range(
    input: &str,
    limits: Limits,
    resolve: impl FnMut(Name<'_>, NameRole) -> Option<Iri<String>>,
) -> Result<DataRange, ParseError> {
    limits.admit(input.len())?;
    let mut tokens = TokenBuffer::default();
    tokens.lex_text(input)?;
    let mut budget = EventBudget::for_names(limits.iri_bytes.get());
    parse_data_range_tokens(&tokens, input.len(), limits, resolve, &mut budget)
}

/// Parse a data range from tokens lexed from `span` source bytes.
pub(crate) fn parse_data_range_tokens(
    tokens: &TokenBuffer,
    span: usize,
    limits: Limits,
    resolve: impl FnMut(Name<'_>, NameRole) -> Option<Iri<String>>,
    budget: &mut EventBudget,
) -> Result<DataRange, ParseError> {
    limits.admit(span)?;
    let mut parser = Parser::new(tokens, span, limits, None, resolve, budget);
    let range = parser.data_range(0)?;
    parser.require_end("end of data range")?;
    Ok(range)
}

impl<'a, F: FnMut(Name<'_>, NameRole) -> Option<Iri<String>>> Parser<'a, F> {
    fn data_range(&mut self, depth: usize) -> Result<DataRange, ParseError> {
        let first = self.data_conjunction(depth)?;
        if !self.word("or")? {
            return Ok(first);
        }
        let mut operands = vec![first];
        loop {
            operands.push(self.data_conjunction(depth)?);
            if !self.word("or")? {
                return DataRange::data_union_of(operands).map_err(ParseError::Structure);
            }
        }
    }

    fn data_conjunction(&mut self, depth: usize) -> Result<DataRange, ParseError> {
        let first = self.data_primary(depth)?;
        if !self.word("and")? {
            return Ok(first);
        }
        let mut operands = vec![first];
        loop {
            operands.push(self.data_primary(depth)?);
            if !self.word("and")? {
                return DataRange::data_intersection_of(operands).map_err(ParseError::Structure);
            }
        }
    }

    pub(crate) fn data_primary(&mut self, depth: usize) -> Result<DataRange, ParseError> {
        let start = self.peek()?.offset;
        self.charge(0, start)?;
        if self.word("not")? {
            return self
                .data_atomic(self.descend(depth, start)?)
                .map(DataRange::data_complement_of);
        }
        self.data_atomic(depth)
    }

    fn data_atomic(&mut self, depth: usize) -> Result<DataRange, ParseError> {
        let token = self.take()?;
        match token.kind {
            Kind::Open => {
                let range = self.data_range(self.descend(depth, token.offset)?)?;
                let close = self.take()?;
                if !matches!(close.kind, Kind::Close) {
                    return Err(ParseError::Syntax {
                        expected: "closing parenthesis",
                        offset: close.offset,
                    });
                }
                Ok(range)
            }
            Kind::OpenEnumeration => self.data_enumeration(),
            _ => {
                let datatype = self.datatype(token)?;
                let next = self.peek()?;
                if next.kind == Kind::OpenFacet {
                    self.cursor = next.next;
                    self.datatype_restriction(datatype)
                } else {
                    Ok(DataRange::datatype(datatype))
                }
            }
        }
    }

    fn data_enumeration(&mut self) -> Result<DataRange, ParseError> {
        let mut values = Vec::new();
        loop {
            values.push(self.literal()?);
            let delimiter = self.take()?;
            match delimiter.kind {
                Kind::Comma => {}
                Kind::CloseEnumeration => {
                    return DataRange::data_one_of(values).map_err(ParseError::Structure);
                }
                _ => {
                    return Err(ParseError::Syntax {
                        expected: "comma or closing brace",
                        offset: delimiter.offset,
                    });
                }
            }
        }
    }

    fn datatype_restriction(&mut self, datatype: Iri<String>) -> Result<DataRange, ParseError> {
        let mut restrictions = Vec::new();
        loop {
            let facet = self.facet()?;
            let value = self.literal()?;
            restrictions.push(FacetRestriction::new(facet, value));
            let delimiter = self.take()?;
            match delimiter.kind {
                Kind::Comma => {}
                Kind::CloseFacet => {
                    return DataRange::datatype_restriction(datatype, restrictions)
                        .map_err(ParseError::Structure);
                }
                _ => {
                    return Err(ParseError::Syntax {
                        expected: "comma or closing facet bracket",
                        offset: delimiter.offset,
                    });
                }
            }
        }
    }

    fn facet(&mut self) -> Result<Iri<String>, ParseError> {
        let token = self.take()?;
        let offset = token.offset;
        // The lexer reads `<` and `>` as comparators only inside `[` … `]`;
        // elsewhere `<` introduces a full IRI, including a datatype's.
        let spelling = match token.kind {
            Kind::Facet(spelling) | Kind::Word(spelling) => spelling,
            _ => {
                return Err(ParseError::Syntax {
                    expected: "datatype facet",
                    offset,
                });
            }
        };
        let facet = FACETS
            .iter()
            .find(|(name, _)| *name == spelling)
            .ok_or(ParseError::Syntax {
                expected: "datatype facet",
                offset,
            })?
            .1;
        self.check_iri_len(facet.as_str(), offset)?;
        Ok(Iri::parse(facet.as_str())
            .expect("built-in facet IRI is valid")
            .into())
    }

    pub(crate) fn datatype(&mut self, token: Token<'a>) -> Result<Iri<String>, ParseError> {
        match token.kind {
            Kind::Word(word) if let Some(datatype) = datatype_keyword(word) => {
                self.resolve_full(datatype.as_str(), NameRole::Datatype, token.offset)
            }
            Kind::Word(word) if !reserved(word) => self.resolve(token, NameRole::Datatype),
            Kind::Full(_) | Kind::Prefixed { .. } => self.resolve(token, NameRole::Datatype),
            _ => Err(ParseError::Syntax {
                expected: "datatype",
                offset: token.offset,
            }),
        }
    }
}

pub(crate) fn datatype_keyword(word: &str) -> Option<OwlDatatype> {
    match word {
        "integer" => Some(OwlDatatype::Integer),
        "decimal" => Some(OwlDatatype::Decimal),
        "float" => Some(OwlDatatype::Float),
        "string" => Some(OwlDatatype::String),
        _ => None,
    }
}

// Manchester spellings are fixed. The shared catalogue owns their IRIs.
const FACETS: [(&str, ConstrainingFacet); 9] = [
    ("length", ConstrainingFacet::Length),
    ("minLength", ConstrainingFacet::MinLength),
    ("maxLength", ConstrainingFacet::MaxLength),
    ("pattern", ConstrainingFacet::Pattern),
    ("langRange", ConstrainingFacet::LangRange),
    ("<=", ConstrainingFacet::MaxInclusive),
    ("<", ConstrainingFacet::MaxExclusive),
    (">=", ConstrainingFacet::MinInclusive),
    (">", ConstrainingFacet::MinExclusive),
];

pub(crate) fn facet_spelling(iri: &Iri<String>) -> Option<&'static str> {
    FACETS
        .iter()
        .find_map(|(spelling, facet)| (facet.as_str() == iri.as_str()).then_some(*spelling))
}
