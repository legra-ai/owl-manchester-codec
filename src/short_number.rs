//! [`ShortNumber`]: a number that needs no quotes.

use owl_structural_model::{ConstrainingFacet, OwlDatatype, OwlLiteral};
use rdf_structural_model::LiteralFacets;

/// A number whose text without quotes is the same literal, with the same datatype
/// and lexical form, by the grammar of W3C, for this crate and for the OWL API.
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

    /// The datatypes with numbers such as `5.0`.
    const FRACTIONS: [OwlDatatype; 3] = [
        OwlDatatype::Decimal,
        OwlDatatype::Double,
        OwlDatatype::Float,
    ];

    /// The datatypes with whole numbers only.
    const INTEGERS: [OwlDatatype; 13] = [
        OwlDatatype::Integer,
        OwlDatatype::NonNegativeInteger,
        OwlDatatype::NonPositiveInteger,
        OwlDatatype::PositiveInteger,
        OwlDatatype::NegativeInteger,
        OwlDatatype::Long,
        OwlDatatype::Int,
        OwlDatatype::Short,
        OwlDatatype::Byte,
        OwlDatatype::UnsignedLong,
        OwlDatatype::UnsignedInt,
        OwlDatatype::UnsignedShort,
        OwlDatatype::UnsignedByte,
    ];

    /// The facets whose value is a length.
    const LENGTHS: [ConstrainingFacet; 3] = [
        ConstrainingFacet::Length,
        ConstrainingFacet::MinLength,
        ConstrainingFacet::MaxLength,
    ];

    /// The datatypes that have those facets.
    const WITH_LENGTH: [OwlDatatype; 11] = [
        OwlDatatype::String,
        OwlDatatype::NormalizedString,
        OwlDatatype::Token,
        OwlDatatype::Language,
        OwlDatatype::Name,
        OwlDatatype::NcName,
        OwlDatatype::Nmtoken,
        OwlDatatype::PlainLiteral,
        OwlDatatype::AnyUri,
        OwlDatatype::HexBinary,
        OwlDatatype::Base64Binary,
    ];

    pub(crate) fn of(literal: &'a OwlLiteral) -> Option<Self> {
        let metadata = literal.metadata();
        if !matches!(metadata.facets(), LiteralFacets::None) {
            return None;
        }
        Self::typed(literal.lexical(), metadata.datatype().as_str())
    }

    /// The number `lexical` of `datatype` as the value of `facet` of
    /// `restricted`, if the OWL API reads its text without quotes as this
    /// number. It gives the number the datatype `restricted`.
    /// `ManchesterWriter::with_short_numbers_in_facets` has the rules.
    pub(crate) fn in_facet(
        lexical: &'a str,
        datatype: &str,
        facet: &str,
        restricted: &str,
    ) -> Option<Self> {
        let is = |iri: &str, any: &[OwlDatatype]| any.iter().any(|one| one.as_str() == iri);
        let is_short = if is(datatype, &[OwlDatatype::Integer]) {
            Self::is_digits(lexical.strip_prefix(['+', '-']).unwrap_or(lexical))
                && (is(restricted, &Self::FRACTIONS)
                    || is(restricted, &Self::INTEGERS)
                    || is(restricted, &Self::WITH_LENGTH)
                        && Self::LENGTHS.iter().any(|length| length.as_str() == facet))
        } else if is(datatype, &[OwlDatatype::Decimal]) {
            Self::is_decimal(lexical) && is(restricted, &Self::FRACTIONS)
        } else if datatype == restricted {
            return Self::typed(lexical, datatype);
        } else {
            false
        };
        is_short.then_some(Self {
            lexical,
            suffix: "",
        })
    }

    fn typed(lexical: &'a str, datatype: &str) -> Option<Self> {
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

    /// The text that Java forms for a float from a thousandth to 9999999, such
    /// as `0.001` or `5.0`. With at most six digits, every version forms the same
    /// one. Outside that range Java writes an exponent, and there the versions
    /// before 19 differ: they form `9.9999998E10` for `1.0E11`.
    fn is_float(text: &str) -> bool {
        let text = text.strip_prefix('-').unwrap_or(text);
        text == "0.0"
            || text.split_once('.').is_some_and(|(whole, fraction)| {
                Self::is_plain(whole)
                    && whole.len() <= 7
                    && Self::is_digits(fraction)
                    && (fraction.len() == 1 || !fraction.ends_with('0'))
                    && (whole != "0" || !fraction.starts_with("000"))
                    && matches!(Self::significant(whole, fraction), 1..=Self::FLOAT_DIGITS)
            })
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
