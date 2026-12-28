//! Skipping to the frames of properties, without keeping a token.

use owl_structural_model::EntityKind;
use rdf_winnow::Input;
use rdf_winnow::owl::OwlName;
use tokio::io::AsyncRead;

use super::{Lexer, Mark};
use crate::ReadError;
use crate::document::keyword::{UnreadConstruct, entity_kind, property_kind};
use crate::tokens::{FacetScope, Lexeme};

/// At what skipping stops. Every token gives an answer, so it is small.
#[derive(Clone, Copy)]
pub(in crate::document) enum Skimmed {
    /// The frame of a property.
    Frame(EntityKind),
    /// The start of a construct that this crate does not read. Its tokens
    /// need not be Manchester tokens.
    Unread(UnreadConstruct),
}

impl<R: AsyncRead + Unpin> Lexer<R> {
    /// Read the tokens up to and including the next `ObjectProperty:`,
    /// `DataProperty:` or `AnnotationProperty:`, or a construct that is not
    /// read. Gives also the offset of the last token. `None` at the end.
    ///
    /// No name can be written like these, so one is always the start of a
    /// frame, wherever it stands in a correct document.
    pub(in crate::document) async fn next_property_frame(
        &mut self,
    ) -> Result<Option<(Skimmed, usize)>, ReadError> {
        let mut facets = FacetScope::default();
        loop {
            if self.skip_to_buffered_token().is_none() && self.skip_blank().await?.is_none() {
                return Ok(None);
            }
            let offset = self.source.offset();
            self.source.places.mark(Mark::Token, offset);
            let mut read = |input: &mut Input<'_>| {
                let lexeme = Lexeme::read(input, facets.active())?;
                facets.follow(&lexeme);
                Ok(Self::skimmed(lexeme))
            };
            let found = match self.source.lex_buffered(&mut read) {
                None => self.source.lex(read).await?,
                Some(found) => found?,
            };
            let found =
                found.map_err(|failure| Self::failure(failure, "Manchester token", offset))?;
            self.source.comments.token();
            if let Some(found) = found {
                return Ok(Some((found, offset)));
            }
        }
    }

    fn skimmed(lexeme: Lexeme<'_>) -> Option<Skimmed> {
        let Lexeme::Name(OwlName::Prefixed(name)) = lexeme else {
            return None;
        };
        // Most names end here, before anything is compared.
        if !name.is_namespace() {
            return None;
        }
        let prefix = name.prefix();
        if let Some(construct) = UnreadConstruct::of(prefix) {
            return Some(Skimmed::Unread(construct));
        }
        if !prefix.ends_with("Property") {
            return None;
        }
        entity_kind(&format!("{prefix}:"))
            .filter(|&kind| property_kind(kind))
            .map(Skimmed::Frame)
    }
}
