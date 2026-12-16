use iri_rfc3987::Iri;
use owl_structural_model::{DataRange, OwlDatatype};

use crate::{Kind, Limits, Name, NameRole, ParseError, Parser, reserved};

/// Parse one complete, bounded Manchester data range.
///
/// This accepts named datatypes and their Boolean combinations. The resolver
/// confirms the datatype role, including for full IRIs and the four fixed
/// datatype keywords. Literal enumerations and facets are unsupported.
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

impl<F: FnMut(Name<'_>, NameRole) -> Option<Iri<String>>> Parser<'_, F> {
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
            Kind::OpenEnumeration => Err(ParseError::Unsupported {
                offset: token.offset,
            }),
            Kind::Word(word) if let Some(datatype) = datatype_keyword(word) => self
                .resolve_full(datatype.as_str(), NameRole::Datatype, token.offset)
                .map(DataRange::datatype),
            Kind::Word(word) if !reserved(word) => self
                .resolve(token, NameRole::Datatype)
                .map(DataRange::datatype),
            Kind::Full(_) => self
                .resolve(token, NameRole::Datatype)
                .map(DataRange::datatype),
            _ => Err(ParseError::Syntax {
                expected: "datatype or grouped data range",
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
