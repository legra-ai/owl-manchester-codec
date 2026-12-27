//! Skipping to the frames of properties, without keeping a token.

use owl_structural_model::EntityKind;
use rdf_winnow::owl::OwlName;
use tokio::io::AsyncRead;

use super::{Lexer, Mark};
use crate::ReadError;
use crate::document::keyword::entity_kind;
use crate::tokens::{FacetScope, Lexeme};

impl<R: AsyncRead + Unpin> Lexer<R> {
    /// Read the tokens up to and including the next `ObjectProperty:`,
    /// `DataProperty:` or `AnnotationProperty:`. `None` at the end.
    ///
    /// No name can be written like these, so one is always the start of a
    /// frame, wherever it stands in a correct document.
    pub(in crate::document) async fn next_property_frame(
        &mut self,
    ) -> Result<Option<EntityKind>, ReadError> {
        let mut facets = FacetScope::default();
        loop {
            if self.skip_to_buffered_token().is_none() && self.skip_blank().await?.is_none() {
                return Ok(None);
            }
            let offset = self.source.offset();
            self.source.places.mark(Mark::Token, offset);
            let kind = self
                .source
                .lex(|input| {
                    let lexeme = Lexeme::read(input, facets.active())?;
                    facets.follow(&lexeme);
                    Ok(Self::frame_kind(lexeme))
                })
                .await?
                .map_err(|failure| Self::failure(failure, "Manchester token", offset))?;
            self.source.comments.token();
            if kind.is_some() {
                return Ok(kind);
            }
        }
    }

    fn frame_kind(lexeme: Lexeme<'_>) -> Option<EntityKind> {
        let Lexeme::Name(OwlName::Prefixed(name)) = lexeme else {
            return None;
        };
        // Most names end here, before anything is compared.
        if !name.is_namespace() || !name.prefix().ends_with("Property") {
            return None;
        }
        entity_kind(&format!("{}:", name.prefix()))
    }
}
