//! Manchester Syntax for a program that takes any ontology format.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_structural_model::{
    DeclarationContext, DeclarationFacts, DocumentBytes, DocumentEvent, DocumentItem,
    DocumentSummary, DocumentSyntax, EntityKinds, EventItems, EventReader, FormatError,
    FormatInput, ImportIri, OntologyFormat, OntologyId, OpenedDocument, Passes, Pulled,
};
use tokio::io::{AsyncRead, BufReader};

use crate::{
    DocumentEvent as Event, DocumentLimits, Limits, ManchesterReader, ParseError, ReadError,
    ReadFailure,
};

/// Reads OWL 2 Manchester Syntax for a loader or a tool that takes any
/// [`OntologyFormat`], and also the forms that the OWL API, and so Protégé and
/// ROBOT, writes ([`GrammarDeviation`](crate::GrammarDeviation)): their
/// meaning is clear.
///
/// The syntax does not say whether `p some x` is about an object property or a
/// data property, and `p` can be declared further on or in an import. So the
/// document is read twice, first for its declarations. A blank node is scoped
/// to its document. A token has at most 1 MiB, and a document at most 4096
/// prefixes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ManchesterFormat;

impl ManchesterFormat {
    const TOKEN: NonZeroUsize = NonZeroUsize::new(1 << 20).expect("1 MiB is not zero");
    const DOCUMENT: DocumentLimits = DocumentLimits {
        token_bytes: Self::TOKEN,
        prefixes: 4096,
    };
    const EXPRESSIONS: Limits = Limits {
        input_bytes: Self::TOKEN,
        iri_bytes: Self::TOKEN,
        depth: Limits::MAX_DEPTH,
    };
    /// No limit on the declarations of a document: they are fewer than its
    /// names, and whoever loads the document holds them as well.
    const DECLARATIONS: NonZeroUsize = NonZeroUsize::MAX;

    async fn reader<S: DocumentBytes>(
        input: &mut FormatInput<'_, S>,
    ) -> Result<ManchesterReader<BufReader<S::Reader>>, FormatError> {
        let bytes = BufReader::new(input.read().await?);
        Ok(ManchesterReader::new(bytes, Self::DOCUMENT)
            .with_blank_scope(input.location().iri().clone())
            .with_owl_api_forms(|_| {}))
    }
}

impl OntologyFormat for ManchesterFormat {
    type Items<S, D>
        = EventItems<Pulled<'static, DocumentEvent>>
    where
        S: DocumentBytes + 'static,
        D: DeclarationContext + 'static;

    fn reads(&self, syntax: DocumentSyntax) -> bool {
        syntax == DocumentSyntax::Manchester
    }

    fn passes(&self, _: DocumentSyntax) -> Passes {
        Passes::Two
    }

    async fn open<S, D>(
        &self,
        mut input: FormatInput<'_, S>,
        declarations: D,
    ) -> Result<OpenedDocument<Self::Items<S, D>>, FormatError>
    where
        S: DocumentBytes + 'static,
        D: DeclarationContext + 'static,
    {
        let mut first = Self::reader(&mut input).await?;
        let declared = first.declared_properties(Self::DECLARATIONS).await?;
        let scope = input.location().iri().clone();
        let reader = Self::reader(&mut input)
            .await?
            .with_declared_properties(Self::EXPRESSIONS, Some(scope), declared)
            .with_declaration_context(declarations);
        OpenedDocument::from_reader(Events(reader)).await
    }

    async fn summarize<S: DocumentBytes + 'static>(
        &self,
        mut input: FormatInput<'_, S>,
    ) -> Result<DocumentSummary<DeclarationFacts>, FormatError> {
        let mut reader = Self::reader(&mut input).await?;
        Ok(reader.summary(Self::DECLARATIONS).await?)
    }

    async fn name<S: DocumentBytes + 'static>(
        &self,
        mut input: FormatInput<'_, S>,
    ) -> Result<Option<OntologyId>, FormatError> {
        let mut events = Events(Self::reader(&mut input).await?);
        Ok(match events.next_event().await? {
            Some(DocumentEvent::Ontology(id)) => Some(id),
            _ => None,
        })
    }

    async fn declared_kinds<S: DocumentBytes + 'static>(
        &self,
        input: FormatInput<'_, S>,
        term: &Iri<String>,
    ) -> Result<EntityKinds, FormatError> {
        let summary = self.summarize(input).await?;
        Ok(summary.declarations().kinds_of(term))
    }
}

/// The events of one document, without its prefixes.
struct Events<R>(ManchesterReader<BufReader<R>>);

impl<R: AsyncRead + Send + Unpin> EventReader for Events<R> {
    async fn next_event(&mut self) -> Result<Option<DocumentEvent>, FormatError> {
        loop {
            return Ok(Some(match self.0.next_event().await? {
                Some(Event::Ontology(id)) => DocumentEvent::Ontology(id),
                Some(Event::Import(iri)) => DocumentEvent::Import(ImportIri::new(iri)),
                Some(Event::OntologyAnnotation(annotation)) => {
                    DocumentEvent::Item(DocumentItem::OntologyAnnotation(annotation))
                }
                Some(Event::Axiom(axiom)) => DocumentEvent::Item(DocumentItem::Axiom(*axiom)),
                Some(Event::Prefix { .. }) => continue,
                Some(Event::End) | None => return Ok(None),
            }));
        }
    }
}

impl From<ReadFailure> for FormatError {
    fn from(failure: ReadFailure) -> Self {
        let error = match failure.error {
            ReadError::Io(error) => Self::read_failed(error),
            error if error.is_limit() => Self::limit(error),
            error => Self::decode(error),
        };
        error.at(failure.position)
    }
}

impl ReadError {
    /// Whether the document may be valid and is larger than the reader takes.
    /// No arm for the rest: a new variant has to be decided here.
    const fn is_limit(&self) -> bool {
        match self {
            Self::TokenLimit { .. }
            | Self::PrefixLimit { .. }
            | Self::AnnotationDepthLimit { .. }
            | Self::AxiomOperandLimit { .. }
            | Self::CommentLimit { .. }
            | Self::EventLimit { .. }
            | Self::DeclaredPropertiesLimit { .. } => true,
            Self::DataRange { error, .. } | Self::ClassExpression { error, .. } => error.is_limit(),
            Self::Io(_)
            | Self::Syntax { .. }
            | Self::StringEscape { .. }
            | Self::IriCharacter { .. }
            | Self::KeywordAsName { .. }
            | Self::Unsupported { .. }
            | Self::OwlApiForm { .. }
            | Self::AmbiguousKeyword { .. }
            | Self::Utf8 { .. }
            | Self::PrefixDeclaration { .. }
            | Self::StandardPrefix { .. }
            | Self::UnknownPrefix { .. }
            | Self::AmbiguousPropertyRole { .. }
            | Self::UnresolvedPropertyRole { .. }
            | Self::DeclarationLookup { .. }
            | Self::Stopped => false,
        }
    }
}

impl ParseError {
    /// The same for an operand. No arm for the rest here either.
    const fn is_limit(&self) -> bool {
        match self {
            Self::InputLimit { .. }
            | Self::IriLimit { .. }
            | Self::DepthLimit { .. }
            | Self::ExpandedLimit { .. } => true,
            Self::InvalidDepth
            | Self::Syntax { .. }
            | Self::StringEscape { .. }
            | Self::IriCharacter { .. }
            | Self::KeywordAsName { .. }
            | Self::Unsupported { .. }
            | Self::Unresolved { .. }
            | Self::AmbiguousProperty { .. }
            | Self::UnresolvedProperty { .. }
            | Self::ResolutionMismatch { .. }
            | Self::Structure(_) => false,
        }
    }
}
