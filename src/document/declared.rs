//! The first pass over a document: only what it declares.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_structural_model::{
    BuiltInEntity, DeclarationFacts, DocumentSummary, Entity, EntityKind, ImportIri,
    OntologyHeader, VocabularyTerm,
};
use tokio::io::AsyncRead;

use super::lexer::{Skimmed, Sought};
use super::{
    DocumentEvent, GrammarDeviation, Kind, ManchesterReader, ReadError, ReadFailure, Stage, Token,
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
        let result = self.collect_properties(held_bytes.get()).await;
        self.end_pass(result)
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

    /// Read the whole document only for its name, version and imports, and for
    /// all entities that its frames declare, holding at most `held_bytes` of
    /// the imports and entities.
    ///
    /// This is [`Self::declared_properties`] for a program that needs to know
    /// more of a document than its properties, such as an ontology pool: one
    /// pass gives both. The declarations are those of the `Declaration` axioms
    /// that [`Self::next_event`] gives, so they also do for
    /// [`Self::with_declared_properties`]. They grow with the document, and
    /// most of it can be classes and individuals. If the properties are
    /// enough, ask only for them.
    ///
    /// ```
    /// use std::num::NonZeroUsize;
    ///
    /// use owl_manchester_codec::{DocumentLimits, ManchesterReader};
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let document = "Ontology: <urn:o> <urn:o:1> Import: <urn:other> \
    ///     Class: <urn:e:Parent> Individual: <urn:e:ann>";
    /// let size = NonZeroUsize::new(1 << 16).ok_or("zero")?;
    /// let limits = DocumentLimits { token_bytes: size, prefixes: 100 };
    ///
    /// let mut first = ManchesterReader::new(document.as_bytes(), limits);
    /// let summary = first.summary(size).await?;
    /// assert_eq!(summary.header().imports().len(), 1);
    /// assert_eq!(summary.declarations().len(), 2);
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// This checks the header, the tokens and the names of the frames, and
    /// nothing else. Each import, and each entity once, counts with the text
    /// of its IRI and 256 bytes. Afterwards the reader is at its end.
    ///
    /// # Errors
    ///
    /// Those of [`Self::declared_properties`], and a [`ReadError::Syntax`] if
    /// [`Self::next_event`] already gave the name of the ontology.
    pub async fn summary(
        &mut self,
        held_bytes: NonZeroUsize,
    ) -> Result<DocumentSummary<DeclarationFacts>, ReadFailure> {
        if self.stopped {
            return Err(ReadFailure::STOPPED);
        }
        self.stopped = true;
        let result = self.collect_summary(held_bytes.get()).await;
        self.end_pass(result)
    }

    /// The reader is at its end if the pass was, and stays stopped otherwise.
    fn end_pass<T>(&mut self, result: Result<T, ReadError>) -> Result<T, ReadFailure> {
        match result {
            Ok(found) => {
                self.stopped = false;
                self.has_event = false;
                self.stage = Stage::Done;
                Ok(found)
            }
            Err(error) => Err(self.failure(error)),
        }
    }

    async fn collect_properties(&mut self, limit: usize) -> Result<DeclarationFacts, ReadError> {
        while self.stage == Stage::Prefixes {
            self.event_budget.start_event();
            self.event().await?;
        }
        self.collect(Sought::Properties, EventBudget::new(limit))
            .await
    }

    async fn collect_summary(
        &mut self,
        limit: usize,
    ) -> Result<DocumentSummary<DeclarationFacts>, ReadError> {
        let mut held = EventBudget::new(limit);
        let header = self.header(&mut held).await?;
        let declared = self.collect(Sought::Entities, held).await?;
        Ok(DocumentSummary::new(header, declared))
    }

    async fn header(&mut self, held: &mut EventBudget) -> Result<OntologyHeader, ReadError> {
        if self.stage != Stage::Prefixes {
            return Err(ReadError::Syntax {
                expected: "the start of the document for a summary",
                offset: self.lexer.offset(),
            });
        }
        let id = loop {
            self.event_budget.start_event();
            if let DocumentEvent::Ontology(id) = self.event().await? {
                break id;
            }
        };
        // bounded: `held`.
        let mut imports = Vec::new();
        loop {
            let token = match self.lookahead.take() {
                Some(token) => Some(token),
                None => self.lexer.next().await?,
            };
            match token {
                Some(token) if token.is_import() => {}
                token => {
                    self.lookahead = token;
                    return Ok(OntologyHeader::new(id, imports));
                }
            }
            self.lexer.start_clause();
            self.event_budget.start_event();
            let token = self.required("import IRI").await?;
            let offset = token.offset;
            let import = self.resolve_iri(token)?;
            Self::hold(held, &import, offset)?;
            imports.push(ImportIri::new(import));
        }
    }

    /// The entities of the frames that are `sought`, from here to the end.
    async fn collect(
        &mut self,
        sought: Sought,
        mut held: EventBudget,
    ) -> Result<DeclarationFacts, ReadError> {
        let mut declared = DeclarationFacts::new();
        loop {
            let kind = match self.lookahead.take() {
                Some(token) => {
                    if let Some(error) = self.unread_token(&token) {
                        return Err(error);
                    }
                    match token.frame(sought) {
                        Some(kind) => kind,
                        None => continue,
                    }
                }
                None => match self.lexer.next_frame(sought).await? {
                    Some((Skimmed::Frame(kind), _)) => kind,
                    Some((Skimmed::Unread(construct), offset)) => {
                        return Err(self.unread_keyword(construct.keyword(), offset));
                    }
                    Some((Skimmed::Prefix, offset)) => return Err(ReadError::late_prefix(offset)),
                    None => return Ok(declared),
                },
            };
            self.lexer.start_clause();
            self.event_budget.start_event();
            let Some(token) = self.declared_name(kind).await? else {
                continue;
            };
            let offset = token.offset;
            let iri = match kind {
                EntityKind::Datatype => self.resolve_datatype(token)?,
                _ => self.resolve_iri(token)?,
            };
            if declared.kinds_of(&iri).is_empty() {
                Self::hold(&mut held, &iri, offset)?;
            }
            declared.declare(&Entity::new(kind, iri));
        }
    }

    /// Count an IRI at `offset` that is held until the end of the pass.
    fn hold(held: &mut EventBudget, iri: &Iri<String>, offset: usize) -> Result<(), ReadError> {
        held.charge(iri.as_str().len())
            .map_err(|Exceeded { limit }| ReadError::DeclaredPropertiesLimit { limit, offset })
    }

    /// The name that a frame declares. `None` for a frame about an anonymous
    /// individual, a class expression or the inverse of a property, which
    /// declares nothing.
    async fn declared_name(&mut self, kind: EntityKind) -> Result<Option<Token>, ReadError> {
        let token = self.required("frame subject").await?;
        // Rare, so an ordinary frame does not make room for them.
        if let Some(construct) = token.starts_form(kind) {
            return Box::pin(self.owl_api_name(construct, token)).await;
        }
        if kind == EntityKind::Class && self.on_deviation.is_some() {
            return Box::pin(self.class_name(token)).await;
        }
        let anonymous = kind == EntityKind::NamedIndividual && token.is_blank();
        Ok((!anonymous).then_some(token))
    }

    /// `token` if it is all that stands after `Class:`, and not the start of an
    /// expression.
    async fn class_name(&mut self, token: Token) -> Result<Option<Token>, ReadError> {
        self.lookahead = self.lexer.next().await?;
        let expression = token.is_name() && self.lookahead.as_ref().is_some_and(Token::is_complex);
        Ok((!expression).then_some(token))
    }

    async fn owl_api_name(
        &mut self,
        construct: GrammarDeviation,
        token: Token,
    ) -> Result<Option<Token>, ReadError> {
        self.owl_api_form(construct, token.offset)?;
        match construct {
            GrammarDeviation::InversePropertyFrame => {
                self.property_iri(token).await?;
                return Ok(None);
            }
            // The next frame comes after the expression.
            GrammarDeviation::ClassExpressionFrame => return Ok(None),
            GrammarDeviation::AnnotationsBeforeName | GrammarDeviation::KeyCommas => {}
        }
        // The annotations are dropped, so the scope of their anonymous
        // individuals does not matter.
        self.blank_scope.get_or_insert_with(|| {
            Iri::parse_owned("urn:unused".to_owned()).expect("an absolute IRI")
        });
        self.operand_annotation_list().await?;
        self.required("name after the annotations").await.map(Some)
    }
}

impl Token {
    /// The kind of the frame that starts with this token, if it is `sought`.
    fn frame(&self, sought: Sought) -> Option<EntityKind> {
        match &self.kind {
            Kind::Word(word) => sought.frame(word.strip_suffix(':')?),
            _ => None,
        }
    }

    fn is_import(&self) -> bool {
        matches!(&self.kind, Kind::Word(word) if word.as_str() == "Import:")
    }
}
