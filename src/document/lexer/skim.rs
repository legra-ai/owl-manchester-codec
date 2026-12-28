//! Skipping to the frames of properties, without keeping a token.

use owl_structural_model::EntityKind;
use rdf_winnow::owl::OwlName;
use tokio::io::AsyncRead;

use super::{Lexer, Mark};
use crate::ReadError;
use crate::document::keyword::{entity_kind, property_kind, unread_construct};
use crate::tokens::{FacetScope, Lexeme};

/// Where skipping stops.
pub(in crate::document) enum Skimmed {
    /// The frame of a property.
    Frame(EntityKind),
    /// The start of a construct that this crate does not read. Its tokens
    /// need not be Manchester tokens.
    Unread {
        keyword: &'static str,
        offset: usize,
    },
}

impl<R: AsyncRead + Unpin> Lexer<R> {
    /// Read the tokens up to and including the next `ObjectProperty:`,
    /// `DataProperty:` or `AnnotationProperty:`, or a construct that is not
    /// read. `None` at the end.
    ///
    /// No name can be written like these, so one is always the start of a
    /// frame, wherever it stands in a correct document.
    pub(in crate::document) async fn next_property_frame(
        &mut self,
    ) -> Result<Option<Skimmed>, ReadError> {
        let mut facets = FacetScope::default();
        loop {
            if self.skip_to_buffered_token().is_none() && self.skip_blank().await?.is_none() {
                return Ok(None);
            }
            let offset = self.source.offset();
            self.source.places.mark(Mark::Token, offset);
            let found = self
                .source
                .lex(|input| {
                    let lexeme = Lexeme::read(input, facets.active())?;
                    facets.follow(&lexeme);
                    Ok(Self::skimmed(lexeme, offset))
                })
                .await?
                .map_err(|failure| Self::failure(failure, "Manchester token", offset))?;
            self.source.comments.token();
            if found.is_some() {
                return Ok(found);
            }
        }
    }

    fn skimmed(lexeme: Lexeme<'_>, offset: usize) -> Option<Skimmed> {
        let Lexeme::Name(OwlName::Prefixed(name)) = lexeme else {
            return None;
        };
        // Most names end here, before anything is compared.
        if !name.is_namespace() {
            return None;
        }
        let prefix = name.prefix();
        if let Some(keyword) = unread_construct(prefix) {
            return Some(Skimmed::Unread { keyword, offset });
        }
        if !prefix.ends_with("Property") {
            return None;
        }
        entity_kind(&format!("{prefix}:"))
            .filter(|&kind| property_kind(kind))
            .map(Skimmed::Frame)
    }
}
