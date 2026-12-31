//! [`FacetNumber`]: whether a number in a facet has quotes.

use iri_rfc3987::Iri;
use rdf_structural_model::DocumentPosition;
use tokio::io::AsyncRead;

use super::{ManchesterReader, lexer::Operand, resolve_document_name};
use crate::{
    Name,
    data_range::{datatype_keyword, facet_of},
    literal::NumberLiteral,
    prefixes::DocumentPrefixes,
    short_number::ShortNumber,
    tokens::{FacetValue, Kind, Token},
};

/// A number in a facet that is one literal with quotes and another without
/// them for the OWL API, such as `5` in `xsd:double[>= 5]`.
///
/// By the W3C grammar `5` and `"5"^^xsd:integer` are the same, and the axiom
/// that is read does not tell which one the document has. The OWL API reads
/// `5` here as `"5.0"^^xsd:double`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FacetNumber {
    /// Whether the document has `"5"^^xsd:integer` and not `5`.
    pub quoted: bool,
    /// Where the number starts, at its quote if it has one.
    pub position: DocumentPosition,
}

/// Receives every [`FacetNumber`].
pub(super) type OnFacetNumber = dyn FnMut(FacetNumber) + Send;

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    /// Report each [`FacetNumber`], before the event that it is in is returned.
    ///
    /// These are the numbers whose datatype is not the restricted one and that
    /// [`with_short_numbers_in_facets`] writes without quotes. So a program that
    /// writes the document again can choose that option by what the document
    /// has. The events are the same with and without this.
    ///
    /// [`with_short_numbers_in_facets`]: crate::ManchesterWriter::with_short_numbers_in_facets
    #[must_use]
    pub fn with_facet_numbers(
        mut self,
        on_number: impl FnMut(FacetNumber) + Send + 'static,
    ) -> Self {
        self.on_facet_number = Some(Box::new(on_number));
        self
    }

    /// Report the numbers of the operand whose tokens the lexer holds.
    pub(super) fn report_facet_numbers(&mut self, operand: &Operand) {
        let Some(on_number) = &mut self.on_facet_number else {
            return;
        };
        for facet in self.lexer.operand.facet_values() {
            if facet.depends_on_quotes(&self.prefixes) {
                on_number(FacetNumber {
                    quoted: matches!(facet.value.kind, Kind::Quoted(_)),
                    position: self.lexer.position(operand.offset + facet.value.offset),
                });
            }
        }
    }
}

impl FacetValue<'_> {
    fn depends_on_quotes(&self, prefixes: &DocumentPrefixes) -> bool {
        let Some(restricted) = Self::datatype(self.restricted, prefixes) else {
            return false;
        };
        let (Kind::Facet(spelling) | Kind::Word(spelling)) = self.facet.kind else {
            return false;
        };
        let Some(facet) = facet_of(spelling) else {
            return false;
        };
        let (lexical, datatype) = match (self.value.kind, self.datatype) {
            (Kind::Number(lexical, kind), _) => {
                let literal = NumberLiteral::new(lexical, kind).literal();
                (lexical, literal.metadata().datatype().clone())
            }
            (Kind::Quoted(lexical), Some(token)) => match Self::datatype(token, prefixes) {
                Some(datatype) => (lexical, datatype),
                None => return false,
            },
            _ => return false,
        };
        datatype != restricted
            && ShortNumber::in_facet(
                lexical,
                datatype.as_str(),
                facet.as_str(),
                restricted.as_str(),
            )
            .is_some()
    }

    fn datatype(token: Token<'_>, prefixes: &DocumentPrefixes) -> Option<Iri<String>> {
        let name = match token.kind {
            Kind::Full(iri) => Name::Full(iri),
            Kind::Word(word) => match datatype_keyword(word) {
                Some(datatype) => return Iri::parse(datatype.as_str()).ok().map(Into::into),
                None => Name::Short(word),
            },
            Kind::Prefixed { text, .. } => Name::Short(text),
            _ => return None,
        };
        resolve_document_name(prefixes, name)
    }
}
