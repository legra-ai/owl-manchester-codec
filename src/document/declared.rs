//! The first pass over a document: only the properties it declares.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_structural_model::{BuiltInEntity, DeclarationFacts, Entity, EntityKind, VocabularyTerm};
use tokio::io::AsyncRead;

use super::keyword::property_kind;
use super::lexer::Skimmed;
use super::{
    GrammarDeviation, Kind, ManchesterReader, ReadError, ReadFailure, Stage, Token, entity_kind,
};
use crate::{
    Limits, NameRole,
    event_budget::{EventBudget, Exceeded},
};

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    /// Read the rest of the document only for the properties that its frames
    /// declare, holding at most `held_bytes` of them.
    ///
    /// A property can be declared after its use, and an expression such as
    /// `p some x` does not tell whether `p` is an object or a data property.
    /// So a program that does not know the properties reads the document
    /// twice: once with this, on a reader of its own, and then with
    /// [`Self::with_declared_properties`]. The result has the object, data and
    /// annotation properties, and no other entity.
    ///
    /// ```
    /// use std::num::NonZeroUsize;
    ///
    /// use owl_manchester_codec::{DocumentLimits, Limits, ManchesterReader};
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let document = "Prefix: : <urn:e:> Ontology: \
    ///     Class: Parent SubClassOf: hasChild some Person \
    ///     ObjectProperty: hasChild";
    /// let size = NonZeroUsize::new(1 << 16).ok_or("zero")?;
    /// let limits = DocumentLimits { token_bytes: size, prefixes: 100 };
    /// let expressions = Limits { input_bytes: size, iri_bytes: size, depth: 32 };
    ///
    /// let mut first = ManchesterReader::new(document.as_bytes(), limits);
    /// let declared = first.declared_properties(size).await?;
    /// let mut reader = ManchesterReader::new(document.as_bytes(), limits)
    ///     .with_declared_properties(expressions, None, declared);
    /// while let Some(event) = reader.next_event().await? {
    ///     println!("{event:?}");
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// This checks the header, the tokens and the names of the property
    /// frames, and nothing else: the second pass finds the other errors. No
    /// token outlives its turn. Each property counts once, with the text of
    /// its IRI and 256 bytes. Afterwards the reader is at its end.
    ///
    /// # Errors
    ///
    /// Those of [`Self::next_event`], and
    /// [`ReadError::DeclaredPropertiesLimit`]. As with that method, an error
    /// or a dropped future stops the reader.
    pub async fn declared_properties(
        &mut self,
        held_bytes: NonZeroUsize,
    ) -> Result<DeclarationFacts, ReadFailure> {
        if self.stopped {
            return Err(ReadFailure::STOPPED);
        }
        self.stopped = true;
        match self.collect_properties(held_bytes.get()).await {
            Ok(declared) => {
                self.stopped = false;
                self.has_event = false;
                self.stage = Stage::Done;
                Ok(declared)
            }
            Err(error) => Err(self.failure(error)),
        }
    }

    /// [`Self::with_class_expressions`] for a document with the properties
    /// `declared`, as [`Self::declared_properties`] gives them. Declare the
    /// properties of its imports in it too, if there are any, or let
    /// [`Self::with_declaration_context`] ask for them. The properties that
    /// OWL 2 itself has, such as `owl:topObjectProperty`, are known.
    #[must_use]
    pub fn with_declared_properties(
        self,
        limits: Limits,
        blank_scope: Option<Iri<String>>,
        declared: DeclarationFacts,
    ) -> Self {
        self.with_class_expressions(limits, blank_scope, move |property, role| {
            let kind = match role {
                NameRole::ObjectProperty => EntityKind::ObjectProperty,
                NameRole::DataProperty => EntityKind::DataProperty,
                NameRole::Class | NameRole::NamedIndividual | NameRole::Datatype => return false,
            };
            declared.kinds_of(property).contains(kind)
                || BuiltInEntity::from_iri(property)
                    .is_some_and(|built_in| built_in.entity_kind() == kind)
        })
    }

    async fn collect_properties(&mut self, limit: usize) -> Result<DeclarationFacts, ReadError> {
        let mut declared = DeclarationFacts::new();
        let mut held = EventBudget::new(limit);
        while self.stage == Stage::Prefixes {
            self.event_budget.start_event();
            self.event().await?;
        }
        loop {
            let kind = match self.lookahead.take() {
                Some(token) => match Self::property_frame(&token) {
                    Some(kind) => kind,
                    None => continue,
                },
                None => match self.lexer.next_property_frame().await? {
                    Some((Skimmed::Frame(kind), _)) => kind,
                    Some((Skimmed::Unread(construct), offset)) => {
                        return Err(self.unread_keyword(construct.keyword(), offset));
                    }
                    None => return Ok(declared),
                },
            };
            self.lexer.start_clause();
            self.event_budget.start_event();
            let Some(token) = self.property_subject(kind).await? else {
                continue;
            };
            let offset = token.offset;
            let property = self.resolve_iri(token)?;
            if declared.kinds_of(&property).is_empty() {
                held.charge(property.as_str().len())
                    .map_err(|Exceeded { limit }| ReadError::DeclaredPropertiesLimit {
                        limit,
                        offset,
                    })?;
            }
            declared.declare(&Entity::new(kind, property));
        }
    }

    /// The name of a property frame; `None` for the inverse of a property,
    /// which declares nothing.
    async fn property_subject(&mut self, kind: EntityKind) -> Result<Option<Token>, ReadError> {
        let token = self.required("frame subject").await?;
        match token.starts_form(kind) {
            None => Ok(Some(token)),
            // Rare, so an ordinary frame does not make room for it.
            Some(construct) => Box::pin(self.owl_api_property(construct, token)).await,
        }
    }

    async fn owl_api_property(
        &mut self,
        construct: GrammarDeviation,
        token: Token,
    ) -> Result<Option<Token>, ReadError> {
        self.owl_api_form(construct, token.offset)?;
        if construct == GrammarDeviation::InversePropertyFrame {
            self.property_iri(token).await?;
            return Ok(None);
        }
        // The annotations are dropped, so the scope of their anonymous
        // individuals does not matter.
        self.blank_scope.get_or_insert_with(|| {
            Iri::parse_owned("urn:unused".to_owned()).expect("an absolute IRI")
        });
        self.operand_annotation_list().await?;
        self.required("name after the annotations").await.map(Some)
    }

    fn property_frame(token: &Token) -> Option<EntityKind> {
        let Kind::Word(word) = &token.kind else {
            return None;
        };
        entity_kind(word).filter(|&kind| property_kind(kind))
    }
}
