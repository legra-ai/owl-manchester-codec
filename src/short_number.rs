//! [`ShortNumber`]: a number that needs no quotes.

use owl_structural_model::{OwlDatatype, OwlLiteral};
use rdf_structural_model::LiteralFacets;

/// A number whose text without quotes is the same literal, with the same datatype
/// and lexical form, by the grammar of W3C, for this crate and for the OWL API
/// 5.5.1.
///
/// The grammar keeps the text of every number. The OWL API keeps that of a
/// decimal, but it reads an integer and a float as a value and forms the text
/// again. So only the text that it forms is short.
/// `ManchesterWriter::with_short_numbers` has the rules.
#[derive(Clone, Copy)]
pub(crate) struct ShortNumber<'a> {
    lexical: &'a str,
    suffix: &'static str,
}

impl<'a> ShortNumber<'a> {
    /// The decimal digits that every `xsd:float` keeps.
    const FLOAT_DIGITS: usize = 6;

    pub(crate) fn of(literal: &'a OwlLiteral) -> Option<Self> {
        let metadata = literal.metadata();
        if !matches!(metadata.facets(), LiteralFacets::None) {
            return None;
        }
        let lexical = literal.lexical();
        let datatype = metadata.datatype().as_str();
        let (is_short, suffix) = if datatype == OwlDatatype::Integer.as_str() {
            (Self::is_integer(lexical), "")
        } else if datatype == OwlDatatype::Decimal.as_str() {
            (Self::is_decimal(lexical), "")
        } else if datatype == OwlDatatype::Float.as_str() {
            (Self::is_float(lexical), "f")
        } else {
            return None;
        };
        is_short.then_some(Self { lexical, suffix })
    }

    /// The text of the number, and what follows it.
    pub(crate) const fn parts(self) -> [&'a str; 2] {
        [self.lexical, self.suffix]
    }

    /// The OWL API takes an integer of more than 32 bits for a decimal, and
    /// drops a plus and leading zeros.
    fn is_integer(text: &str) -> bool {
        text != "-0"
            && Self::is_plain(text.strip_prefix('-').unwrap_or(text))
            && text.parse::<i32>().is_ok()
    }

    /// The `decimalLiteral` of W3C: digits on both sides of the point. The OWL
    /// API and the reader of this crate also take `.5`.
    fn is_decimal(text: &str) -> bool {
        text.strip_prefix(['+', '-'])
            .unwrap_or(text)
            .split_once('.')
            .is_some_and(|(whole, fraction)| Self::is_digits(whole) && Self::is_digits(fraction))
    }

    /// The text that Java forms for a float: `0.001` to `9999999.0`, and beyond
    /// that `1.0E7` or `1.5E-5`. With at most six digits, no other text is
    /// shorter for the same float.
    fn is_float(text: &str) -> bool {
        let text = text.strip_prefix('-').unwrap_or(text);
        let (mantissa, exponent) = match text.split_once('E') {
            Some((mantissa, exponent)) => (mantissa, Some(exponent)),
            None => (text, None),
        };
        let Some((whole, fraction)) = mantissa.split_once('.') else {
            return false;
        };
        if !Self::is_plain(whole)
            || !Self::is_digits(fraction)
            || (fraction.len() > 1 && fraction.ends_with('0'))
        {
            return false;
        }
        if mantissa == "0.0" {
            return exponent.is_none();
        }
        if Self::significant(whole, fraction) > Self::FLOAT_DIGITS {
            return false;
        }
        match exponent {
            // From a thousandth on, and with at most seven digits before the
            // point.
            None => whole.len() <= 7 && (whole != "0" || !fraction.starts_with("000")),
            // The normal floats, without the last power of ten on either side.
            Some(exponent) => {
                whole.len() == 1
                    && whole != "0"
                    && Self::is_plain(exponent.strip_prefix('-').unwrap_or(exponent))
                    && matches!(exponent.parse::<i8>(), Ok(-37..=-4 | 7..=37))
            }
        }
    }

    /// How many digits are left without the zeros at both ends.
    fn significant(whole: &str, fraction: &str) -> usize {
        whole
            .bytes()
            .chain(fraction.bytes())
            .skip_while(|digit| *digit == b'0')
            .zip(1..)
            .filter(|(digit, _)| *digit != b'0')
            .last()
            .map_or(0, |(_, count)| count)
    }

    /// Digits without a zero before them.
    fn is_plain(text: &str) -> bool {
        Self::is_digits(text) && (text.len() == 1 || !text.starts_with('0'))
    }

    fn is_digits(text: &str) -> bool {
        !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
    }
}
