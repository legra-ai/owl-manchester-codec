use iri_rfc3987::Iri;
use owl_structural_model::{DataRange, OwlDatatype};

use crate::{Kind, Limits, Name, NameRole, ParseError, Parser, Token, reserved};

/// Parse one complete, bounded Manchester data range.
///
/// This accepts named datatypes and their Boolean combinations. The resolver
/// confirms the datatype role, including for full IRIs and the four fixed
/// datatype keywords. Literal enumerations are supported. Facets are unsupported.
pub fn parse_data_range(
    input: &str,
    limits: Limits,
    resolve: impl FnMut(Name<'_>, NameRole) -> Option<Iri<String>>,
) -> Result<DataRange, ParseError> {
    let mut parser = Parser::new(input, limits, None, resolve)?;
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

    fn data_primary(&mut self, depth: usize) -> Result<DataRange, ParseError> {
        let start = self.peek()?.offset;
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
                if close.kind != Kind::Close {
                    return Err(ParseError::Syntax {
                        expected: "closing parenthesis",
                        offset: close.offset,
                    });
                }
                Ok(range)
            }
            Kind::OpenEnumeration => self.data_enumeration(),
            _ => self.datatype(token).map(DataRange::datatype),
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

    pub(crate) fn datatype(&mut self, token: Token<'a>) -> Result<Iri<String>, ParseError> {
        match token.kind {
            Kind::Word(word) if let Some(datatype) = datatype_keyword(word) => {
                self.resolve_full(datatype.as_str(), NameRole::Datatype, token.offset)
            }
            Kind::Word(word) if !reserved(word) => self.resolve(token, NameRole::Datatype),
            Kind::Full(_) => self.resolve(token, NameRole::Datatype),
            _ => Err(ParseError::Syntax {
                expected: "datatype",
                offset: token.offset,
            }),
        }
    }
}

fn datatype_keyword(word: &str) -> Option<OwlDatatype> {
    match word {
        "integer" => Some(OwlDatatype::Integer),
        "decimal" => Some(OwlDatatype::Decimal),
        "float" => Some(OwlDatatype::Float),
        "string" => Some(OwlDatatype::String),
        _ => None,
    }
}
