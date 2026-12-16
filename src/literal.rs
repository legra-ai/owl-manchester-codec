use iri_rfc3987::Iri;
use owl_structural_model::{OwlDatatype, OwlLiteral};
use rdf_structural_model::LanguageTag;

use crate::{Kind, Name, NameRole, ParseError, Parser};

impl<F: FnMut(Name<'_>, NameRole) -> Option<Iri<String>>> Parser<'_, F> {
    pub(crate) fn literal(&mut self) -> Result<OwlLiteral, ParseError> {
        let offset = self.skip_space();
        let literal = if self.input.as_bytes().get(offset) == Some(&b'"') {
            self.quoted_literal(offset)?
        } else {
            let token = self.take()?;
            if let Kind::Word(word) = token.kind
                && let Some(literal) = numeric_literal(word)
            {
                literal
            } else {
                return Err(ParseError::Syntax {
                    expected: "literal",
                    offset,
                });
            }
        };
        self.check_iri_len(literal.metadata().datatype().as_str(), offset)?;
        Ok(literal)
    }

    fn quoted_literal(&mut self, start: usize) -> Result<OwlLiteral, ParseError> {
        let lexical = self.quoted_string(start)?;
        let suffix = self.skip_space();
        if self.input[suffix..].starts_with("^^") {
            self.cursor = suffix + 2;
            let token = self.take()?;
            let datatype = self.datatype(token)?;
            OwlLiteral::typed(lexical, datatype).map_err(|_| ParseError::Syntax {
                expected: "datatype without language or direction facets",
                offset: token.offset,
            })
        } else if self.input.as_bytes().get(suffix) == Some(&b'@') {
            let token = self.take()?;
            let language = LanguageTag::try_new(self.input[suffix + 1..token.end].to_owned())
                .map_err(|_| ParseError::Syntax {
                    expected: "BCP 47 language tag",
                    offset: token.offset,
                })?;
            Ok(OwlLiteral::language_tagged(lexical, language))
        } else {
            Ok(OwlLiteral::string(lexical))
        }
    }

    fn quoted_string(&mut self, start: usize) -> Result<String, ParseError> {
        let mut output = String::new();
        let mut characters = self.input[start + 1..].char_indices();
        while let Some((index, ch)) = characters.next() {
            match ch {
                '"' => {
                    self.cursor = start + index + 2;
                    return Ok(output);
                }
                '\\' => match characters.next() {
                    Some((_, escaped)) if is_quoted_escape(escaped) => output.push(escaped),
                    _ => {
                        return Err(ParseError::Syntax {
                            expected: "escaped quotation mark or backslash",
                            offset: start + index + 1,
                        });
                    }
                },
                _ => output.push(ch),
            }
        }
        Err(ParseError::Syntax {
            expected: "closing quotation mark",
            offset: self.input.len(),
        })
    }
}

pub(crate) fn is_quoted_escape(ch: char) -> bool {
    matches!(ch, '"' | '\\')
}

pub(crate) fn numeric_literal(word: &str) -> Option<OwlLiteral> {
    let (lexical, datatype) = numeric_parts(word)?;
    let iri = Iri::parse(datatype.as_str())
        .expect("built-in OWL datatype IRI is valid")
        .into();
    Some(OwlLiteral::typed(lexical, iri).expect("numeric datatype has no language facets"))
}

fn numeric_parts(word: &str) -> Option<(&str, OwlDatatype)> {
    if let Some(lexical) = word.strip_suffix(['f', 'F']) {
        let unsigned = without_sign(lexical);
        let mantissa = if let Some((mantissa, exponent)) = unsigned.split_once(['e', 'E']) {
            if !digits(without_sign(exponent)) {
                return None;
            }
            mantissa
        } else {
            unsigned
        };
        let valid = if let Some((whole, fraction)) = mantissa.split_once('.') {
            (whole.is_empty() || digits(whole)) && digits(fraction)
        } else {
            digits(mantissa)
        };
        return valid.then_some((lexical, OwlDatatype::Float));
    }

    let unsigned = without_sign(word);
    if let Some((whole, fraction)) = unsigned.split_once('.') {
        (digits(whole) && digits(fraction)).then_some((word, OwlDatatype::Decimal))
    } else {
        digits(unsigned).then_some((word, OwlDatatype::Integer))
    }
}

fn without_sign(text: &str) -> &str {
    text.strip_prefix(['+', '-']).unwrap_or(text)
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}
