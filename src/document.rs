use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_structural_model::{Annotation, Axiom, OntologyId};
use rdf_structural_model::DocumentPosition;
use tokio::io::AsyncRead;

use crate::{
    Limits, NameRole, budget::MemoryPlan, event_budget::EventBudget, prefixes::DocumentPrefixes,
};

mod annotation;
mod buffers;
pub use buffers::ReaderBuffers;
mod clause;
mod commented;
mod declared;
use clause::unannotated_list_operand;
mod error;
pub use error::ReadError;
mod event;
mod frame;
use frame::{AnnotationPropertyClause, FrameList, FrameSubject, Stage, WholeClassAxiom};
mod individual;
use individual::IndividualRelation;
mod key;
use key::KeyProperty;
mod keyword;
use keyword::{entity_kind, frame_clause, ontology_body};
mod name;
use name::resolve_document_name;
mod property_list;
use property_list::PropertyList;
mod property;
use property::{PropertyDescriptionClause, PropertyRelation};
mod lexer;
use lexer::{Kind, Lexer, Token};
mod operand;
use operand::AnnotatedClass;

/// Resource bounds for the Manchester document reader.
///
/// The same byte limit applies to comments, token payloads, and expanded IRIs.
#[derive(Clone, Copy, Debug)]
pub struct DocumentLimits {
    pub token_bytes: NonZeroUsize,
    pub prefixes: usize,
}

/// One pull-based event from a Manchester document.
///
/// Consumers must receive `End` before accepting the entire input. Earlier
/// events can precede a later error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentEvent {
    Prefix {
        name: String,
        namespace: Iri<String>,
    },
    Ontology(OntologyId),
    Import(Iri<String>),
    OntologyAnnotation(Box<Annotation>),
    Axiom(Box<Axiom>),
    End,
}

type PropertyResolver = dyn FnMut(&Iri<String>, NameRole) -> bool + Send;

struct ClassExpressions {
    limits: Limits,
    resolve_property: Box<PropertyResolver>,
}

/// Tokio pull reader for Manchester headers, annotations and supported frame clauses.
///
/// The reader uses bounded read-ahead, token and prefix storage. It
/// leaves import resolution to the caller. Annotation depth and operand counts
/// are bounded. Unsupported frame clauses produce typed errors. Dropping
/// an in-flight call can consume input, so later calls refuse to resume.
///
/// One byte order mark at the very start of the source is skipped. It counts
/// in positions, which are those in the source.
pub struct ManchesterReader<R> {
    lexer: Lexer<R>,
    limits: DocumentLimits,
    prefixes: DocumentPrefixes,
    lookahead: Option<Token>,
    stage: Stage,
    stopped: bool,
    class_expressions: Option<ClassExpressions>,
    blank_scope: Option<Iri<String>>,
    axiom_operand_limit: NonZeroUsize,
    annotation_depth: usize,
    /// What the event being read may still hold.
    event_budget: EventBudget,
    failed_at: Option<DocumentPosition>,
    /// Whether an event was returned.
    has_event: bool,
}

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    /// The default input buffer, see [`Self::with_memory_budget`].
    pub const READ_AHEAD_BYTES: usize = MemoryPlan::FIRST_INPUT;
    /// The operands allowed by default. Their structure takes no more than
    /// the default size of an event.
    pub const DEFAULT_AXIOM_OPERAND_LIMIT: usize = 1 << 18;

    /// Read `source` with names only.
    ///
    /// Not all of the syntax can be read this way. A class expression such as
    /// `p some x`, a data range, `HasKey:`, `EquivalentProperties:` and
    /// `DisjointProperties:` are errors, because a document need not tell
    /// before such a place whether a property is an object or a data
    /// property. For any document, first read what it declares with
    /// [`Self::declared_properties`] and give that to
    /// [`Self::with_declared_properties`].
    pub fn new(source: R, limits: DocumentLimits) -> Self {
        Self::with_buffers(source, limits, ReaderBuffers::new())
    }

    /// Enable complex class descriptions and data ranges in frame clauses
    /// with an explicit per-operand byte and depth budget. The property resolver receives expanded IRIs and
    /// confirms object and data roles, including declarations from imports.
    /// [`Self::with_declared_properties`]
    /// supplies one for the document itself.
    /// A supplied scope applies to the entire document. Passing `None` keeps
    /// any scope already set with `with_blank_scope`.
    pub fn with_class_expressions(
        mut self,
        limits: Limits,
        blank_scope: Option<Iri<String>>,
        resolve_property: impl FnMut(&Iri<String>, NameRole) -> bool + Send + 'static,
    ) -> Self {
        if let Some(scope) = blank_scope {
            self.blank_scope = Some(scope);
        }
        self.class_expressions = Some(ClassExpressions {
            limits,
            resolve_property: Box::new(resolve_property),
        });
        self
    }

    /// Set the caller-owned identity scope for anonymous individuals.
    ///
    /// Reuse it for related fields from this document and choose a distinct
    /// scope for each independently parsed document.
    #[must_use]
    pub fn with_blank_scope(mut self, scope: Iri<String>) -> Self {
        self.blank_scope = Some(scope);
        self
    }

    /// Limit operands for a whole-list axiom, one annotation tree, or all
    /// annotations on one fact.
    ///
    /// Clauses that emit an axiom for each item may contain more items. The
    /// default is [`Self::DEFAULT_AXIOM_OPERAND_LIMIT`].
    pub fn with_axiom_operand_limit(mut self, limit: NonZeroUsize) -> Self {
        self.axiom_operand_limit = limit;
        self
    }

    /// Set how deep annotations on annotations may nest (default: 64). A
    /// depth above [`Limits::MAX_DEPTH`] is lowered to it.
    #[must_use]
    pub const fn with_annotation_depth_limit(mut self, depth: NonZeroUsize) -> Self {
        self.annotation_depth = Limits::capped(depth);
        self
    }

    /// Set the maximum size of one event, which bounds the memory it takes.
    ///
    /// Every IRI, literal and blank node counts with its text after prefix
    /// expansion, including the document scope of a blank node, and 256 bytes
    /// for the structure around it; so does every nested class expression and
    /// data range. The default is 64 MiB, or four times
    /// [`DocumentLimits::token_bytes`] if that is more.
    #[must_use]
    pub fn with_event_bytes_limit(mut self, limit: NonZeroUsize) -> Self {
        self.event_budget = EventBudget::new(limit.get());
        self
    }

    /// The byte offset and line at which reading failed: the place the error
    /// reports, also inside a class expression or data range.
    ///
    /// `None` until reading fails, and also when that says nothing about the
    /// document: the source failed, a read was cancelled, the reader had
    /// stopped already, or [`Limits::depth`] is not a valid setting. The
    /// position does not depend on how the source divides the document into
    /// reads.
    pub const fn error_position(&self) -> Option<DocumentPosition> {
        self.failed_at
    }

    /// Where the last event starts that [`Self::next_event`] returned: the
    /// byte offset and line of its keyword, such as `Class:` or `SubClassOf:`.
    /// A clause with several items can give an event for each; those after the
    /// first start at their item, or its annotations. [`DocumentEvent::End`]
    /// is at the end of the document. Comments above an event come before its
    /// start.
    ///
    /// `None` before the first event, and after reading failed or was
    /// cancelled. The bytes and lines are counted once for all calls.
    pub fn event_position(&mut self) -> Option<DocumentPosition> {
        (self.has_event && !self.stopped).then(|| self.lexer.event_position())
    }

    /// Read the next event; `None` after [`DocumentEvent::End`].
    ///
    /// Dropping the future once it was polled and before it is ready stops
    /// the reader, because a part of an event may have been consumed: every
    /// later call returns [`ReadError::Stopped`].
    pub async fn next_event(&mut self) -> Result<Option<DocumentEvent>, ReadError> {
        if self.stopped {
            return Err(ReadError::Stopped);
        }
        if self.stage == Stage::Done {
            return Ok(None);
        }
        self.stopped = true;
        self.event_budget.start_event();
        match self.event().await {
            Ok(event) => {
                self.stopped = false;
                self.has_event = true;
                self.end_event(&event);
                Ok(Some(event))
            }
            Err(error) => {
                self.failed_at = error.offset().map(|offset| self.lexer.position(offset));
                Err(error)
            }
        }
    }
}
