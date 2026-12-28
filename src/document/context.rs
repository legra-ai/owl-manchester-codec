//! Declarations outside the document, asked for while it is read.

use std::{collections::HashMap, future::Future, pin::Pin};

use iri_rfc3987::Iri;
use owl_structural_model::{DeclarationContext, DeclarationLookupError, EntityKind, EntityKinds};
use tokio::io::AsyncRead;

use super::{ManchesterReader, ReadError, lexer::Operand, resolve_document_name};
use crate::{
    Name, NameRole,
    event_budget::{EventBudget, Exceeded},
    prefixes::DocumentPrefixes,
    tokens::{Kind, TokenBuffer},
};

type Lookup<'a> =
    Pin<Box<dyn Future<Output = Result<EntityKinds, DeclarationLookupError>> + Send + 'a>>;

/// [`DeclarationContext`] without its type, so that the reader needs no
/// parameter for it.
trait Outside: Send + Sync {
    fn kinds<'a>(&'a self, entity: &'a Iri<String>) -> Lookup<'a>;
}

impl<D: DeclarationContext> Outside for D {
    fn kinds<'a>(&'a self, entity: &'a Iri<String>) -> Lookup<'a> {
        Box::pin(self.declared_kinds(entity))
    }
}

/// The context of a document, and the properties it was asked about.
pub(super) struct OutsideProperties {
    context: Box<dyn Outside>,
    // bounded: `KEPT_BYTES` and the names of one event, see `start`.
    known: HashMap<Iri<String>, EntityKinds>,
    held: EventBudget,
}

impl OutsideProperties {
    /// The answers that are kept for later events.
    const KEPT_BYTES: usize = 1 << 20;

    fn new(context: impl DeclarationContext + 'static) -> Self {
        Self {
            context: Box::new(context),
            known: HashMap::new(),
            held: EventBudget::new(0),
        }
    }

    /// Whether the context declares `property` with the kind of `role`. It
    /// was asked before.
    pub(super) fn confirms(&self, property: &Iri<String>, role: NameRole) -> bool {
        let kind = match role {
            NameRole::ObjectProperty => EntityKind::ObjectProperty,
            NameRole::DataProperty => EntityKind::DataProperty,
            NameRole::Class | NameRole::NamedIndividual | NameRole::Datatype => return false,
        };
        self.known
            .get(property)
            .is_some_and(|kinds| kinds.contains(kind))
    }

    /// Make room for the properties of one operand of an event that may hold
    /// `event_bytes`. An operand with more cannot be read either.
    fn start(&mut self, event_bytes: usize) {
        let used = if self.held.used() > Self::KEPT_BYTES {
            self.known.clear();
            0
        } else {
            self.held.used()
        };
        self.held = EventBudget::resumed(Self::KEPT_BYTES.saturating_add(event_bytes), used);
    }

    async fn ask(&mut self, property: Iri<String>, offset: usize) -> Result<(), Refused> {
        if self.known.contains_key(&property) {
            return Ok(());
        }
        self.held
            .charge(property.as_str().len())
            .map_err(|Exceeded { .. }| Refused::Limit { offset })?;
        let kinds = self
            .context
            .kinds(&property)
            .await
            .map_err(|error| Refused::Lookup { offset, error })?;
        self.known.insert(property, kinds);
        Ok(())
    }

    /// Ask for every property of the expression in `tokens`, which starts at
    /// `start` in the document.
    async fn ask_all(
        &mut self,
        tokens: &TokenBuffer,
        prefixes: &DocumentPrefixes,
        start: usize,
    ) -> Result<(), Refused> {
        for token in tokens.property_names() {
            let name = match token.kind {
                Kind::Full(iri) => Name::Full(iri),
                Kind::Word(text) | Kind::Prefixed { text, .. } => Name::Short(text),
                _ => continue,
            };
            // The parser reports a name without a meaning.
            if let Some(property) = resolve_document_name(prefixes, name) {
                self.ask(property, start + token.offset).await?;
            }
        }
        Ok(())
    }
}

/// Why the kinds of the property at `offset` are not known.
enum Refused {
    Limit {
        offset: usize,
    },
    Lookup {
        offset: usize,
        error: DeclarationLookupError,
    },
}

impl Refused {
    fn into_error(self, limit: usize) -> ReadError {
        match self {
            Self::Limit { offset } => ReadError::EventLimit { limit, offset },
            Self::Lookup { offset, error } => ReadError::DeclarationLookup { offset, error },
        }
    }
}

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    /// Also ask `context` which kind a property has, for properties that the
    /// ontologies declare that this document imports.
    ///
    /// `context` adds to [`Self::with_declared_properties`] or
    /// [`Self::with_class_expressions`], one of which is needed as well: a
    /// property has the kinds that either of them gives. So the result is the
    /// same as with the declarations of all imports in
    /// [`Self::with_declared_properties`], but only the properties that this
    /// document uses are looked up, and nobody has to hold the others.
    ///
    /// ```
    /// use std::num::NonZeroUsize;
    ///
    /// use owl_manchester_codec::{
    ///     DeclarationFacts, DocumentLimits, Limits, ManchesterReader, ReadFailure,
    /// };
    /// use owl_structural_model::DeclarationContext;
    ///
    /// /// `declared` is what `declared_properties` gave for this document.
    /// async fn read(
    ///     document: &[u8],
    ///     declared: DeclarationFacts,
    ///     imports: impl DeclarationContext + 'static,
    /// ) -> Result<(), ReadFailure> {
    ///     let size = NonZeroUsize::MIN.saturating_add(1 << 16);
    ///     let limits = DocumentLimits { token_bytes: size, prefixes: 100 };
    ///     let expressions = Limits { input_bytes: size, iri_bytes: size, depth: 32 };
    ///     let mut reader = ManchesterReader::new(document, limits)
    ///         .with_declared_properties(expressions, None, declared)
    ///         .with_declaration_context(imports);
    ///     while let Some(event) = reader.next_event().await? {
    ///         println!("{event:?}");
    ///     }
    ///     Ok(())
    /// }
    /// ```
    ///
    /// The reader waits for the context before it reads an expression, a key,
    /// a list of properties, or a fact with `true` or `false`. It asks for
    /// each property once, and again only if the answers took more than 1 MiB
    /// in between. A property that is declared nowhere is the same error as
    /// without a context; a failed lookup is
    /// [`ReadError::DeclarationLookup`].
    #[must_use]
    pub fn with_declaration_context(mut self, context: impl DeclarationContext + 'static) -> Self {
        self.outside = Some(Box::new(OutsideProperties::new(context)));
        self
    }

    /// Whether kinds of properties are asked for outside the document. Then
    /// the caller boxes the question, so that a reader without a context makes
    /// no room for it.
    #[inline]
    pub(super) const fn asks_outside(&self) -> bool {
        self.outside.is_some() && self.class_expressions.is_some()
    }

    /// Ask for the properties of the operand whose tokens the lexer holds.
    pub(super) async fn ask_for_operand(&mut self, operand: &Operand) -> Result<(), ReadError> {
        let Some(outside) = &mut self.outside else {
            return Ok(());
        };
        let limit = self.event_budget.limit();
        outside.start(limit);
        outside
            .ask_all(&self.lexer.operand, &self.prefixes, operand.offset)
            .await
            .map_err(|refused| refused.into_error(limit))
    }

    /// Ask for one property, which is named at `offset`.
    pub(super) async fn ask_for_property(
        &mut self,
        property: &Iri<String>,
        offset: usize,
    ) -> Result<(), ReadError> {
        let Some(outside) = &mut self.outside else {
            return Ok(());
        };
        let limit = self.event_budget.limit();
        outside.start(limit);
        outside
            .ask(property.clone(), offset)
            .await
            .map_err(|refused| refused.into_error(limit))
    }

    /// Whether `property` has `role`, by the resolver of the caller or a
    /// declaration outside the document.
    pub(super) fn has_role(&mut self, property: &Iri<String>, role: NameRole) -> bool {
        self.class_expressions
            .as_mut()
            .is_some_and(|enabled| (enabled.resolve_property)(property, role))
            || self
                .outside
                .as_ref()
                .is_some_and(|outside| outside.confirms(property, role))
    }
}
