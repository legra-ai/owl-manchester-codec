//! Where the values of facets are among the tokens of an operand.

use super::{Kind, Token, TokenBuffer};

/// One value of a facet, as its tokens: `xsd:double[>= "5"^^xsd:integer]`.
pub(crate) struct FacetValue<'a> {
    /// The datatype before the bracket.
    pub(crate) restricted: Token<'a>,
    pub(crate) facet: Token<'a>,
    /// The number or the quoted text.
    pub(crate) value: Token<'a>,
    /// The datatype after the quotes.
    pub(crate) datatype: Option<Token<'a>>,
}

/// The values of the facets in tokens that were parsed without an error.
pub(crate) struct FacetValues<'a> {
    tokens: &'a TokenBuffer,
    cursor: usize,
    /// The token before the cursor.
    last: Option<Token<'a>>,
    /// The datatype whose facets the cursor is in.
    restricted: Option<Token<'a>>,
}

impl TokenBuffer {
    pub(crate) const fn facet_values(&self) -> FacetValues<'_> {
        FacetValues {
            tokens: self,
            cursor: 0,
            last: None,
            restricted: None,
        }
    }
}

impl<'a> Iterator for FacetValues<'a> {
    type Item = FacetValue<'a>;

    fn next(&mut self) -> Option<FacetValue<'a>> {
        loop {
            let token = self.tokens.get(self.cursor, 0);
            self.cursor = token.next;
            let last = self.last.replace(token);
            match (token.kind, self.restricted) {
                (Kind::End, _) => return None,
                (Kind::OpenFacet, _) => self.restricted = last,
                (Kind::CloseFacet, _) => self.restricted = None,
                (Kind::Number(..) | Kind::Quoted(_), Some(restricted)) => {
                    let marker = self.tokens.get(self.cursor, 0);
                    let datatype = matches!(marker.kind, Kind::DatatypeMarker)
                        .then(|| self.tokens.get(marker.next, 0));
                    return Some(FacetValue {
                        restricted,
                        facet: last?,
                        value: token,
                        datatype,
                    });
                }
                _ => {}
            }
        }
    }
}
