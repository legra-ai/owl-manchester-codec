//! Where the properties of a class expression are among its tokens.

use super::{Kind, Token, TokenBuffer};

/// The tokens that can name a property of an expression: a name after
/// `inverse`, and one before the operator of a restriction.
///
/// This finds every name that the parser resolves as a property. In text that
/// is no expression it can also give a name that the parser never reads.
pub(crate) struct PropertyNames<'a> {
    tokens: &'a TokenBuffer,
    cursor: usize,
    after_inverse: bool,
}

impl TokenBuffer {
    pub(crate) const fn property_names(&self) -> PropertyNames<'_> {
        PropertyNames {
            tokens: self,
            cursor: 0,
            after_inverse: false,
        }
    }
}

impl<'a> PropertyNames<'a> {
    fn before_operator(&self) -> bool {
        matches!(
            self.tokens.get(self.cursor, 0).kind,
            Kind::Word("some" | "only" | "value" | "min" | "max" | "exactly" | "Self")
        )
    }
}

impl<'a> Iterator for PropertyNames<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            let token = self.tokens.get(self.cursor, 0);
            self.cursor = token.next;
            match token.kind {
                Kind::End => return None,
                Kind::Word("inverse") => self.after_inverse = true,
                // The property of `inverse (p)`.
                Kind::Open => {}
                kind => {
                    let inverse = std::mem::take(&mut self.after_inverse);
                    if kind.is_name() && (inverse || self.before_operator()) {
                        return Some(token);
                    }
                }
            }
        }
    }
}
