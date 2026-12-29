//! Skipping to the frames that declare something, without keeping a token.

use owl_structural_model::EntityKind;
use rdf_winnow::Input;
use rdf_winnow::owl::OwlName;
use tokio::io::AsyncRead;

use super::{Lexer, Mark};
use crate::ReadError;
use crate::document::keyword::{UnreadConstruct, frame_kind};
use crate::tokens::{FacetScope, Lexeme};

/// The frames that a first pass looks for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::document) enum Sought {
    /// Those of object, data and annotation properties.
    Properties,
    /// Those of all entities.
    Entities,
}

impl Sought {
    /// The kind of the frame that starts with `prefix:`, if it is sought.
    pub(in crate::document) fn frame(self, prefix: &str) -> Option<EntityKind> {
        // A cheap look first: there are more other frames.
        if self == Self::Properties && !prefix.ends_with("Property") {
            return None;
        }
        frame_kind(prefix)
    }
}

/// At what skipping stops. Every token gives an answer, so it is small.
#[derive(Clone, Copy)]
pub(in crate::document) enum Skimmed {
    /// A frame that is sought.
    Frame(EntityKind),
    /// The start of a construct that this crate does not read. Its tokens
    /// need not be Manchester tokens.
    Unread(UnreadConstruct),
    /// A `Prefix:`, which can stand only before `Ontology:`.
    Prefix,
}

impl<R: AsyncRead + Unpin> Lexer<R> {
    /// Read the tokens up to and including the next keyword of a frame that is
    /// `sought`, or something that is refused there. Gives also the offset of the
    /// last token. `None` at the end.
    ///
    /// No name can be written like these, so one is always the start of a
    /// frame, wherever it stands in a correct document.
    pub(in crate::document) async fn next_frame(
        &mut self,
        sought: Sought,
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
                Ok(Self::skimmed(lexeme, sought))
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

    fn skimmed(lexeme: Lexeme<'_>, sought: Sought) -> Option<Skimmed> {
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
        if prefix == "Prefix" {
            return Some(Skimmed::Prefix);
        }
        sought.frame(prefix).map(Skimmed::Frame)
    }
}
