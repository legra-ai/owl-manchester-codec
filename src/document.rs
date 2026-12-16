use std::{collections::BTreeMap, num::NonZeroUsize};

use iri_rfc3987::Iri;
use owl_structural_model::{Annotation, Axiom, OntologyId};
use tokio::io::AsyncRead;

use crate::{Limits, NameRole};

mod annotation;
mod clause;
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
/// The reader uses fixed read-ahead and bounded token and prefix storage. It
/// leaves import resolution to the caller. Annotation depth and operand counts
/// are bounded. Unsupported frame clauses produce typed errors. Dropping
/// an in-flight call can consume input, so later calls refuse to resume.
pub struct ManchesterReader<R> {
    lexer: Lexer<R>,
    limits: DocumentLimits,
    prefixes: BTreeMap<String, Iri<String>>,
    lookahead: Option<Token>,
    stage: Stage,
    stopped: bool,
    class_expressions: Option<ClassExpressions>,
    blank_scope: Option<Iri<String>>,
    axiom_operand_limit: NonZeroUsize,
}

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    pub const READ_AHEAD_BYTES: usize = 8192;
    pub const DEFAULT_AXIOM_OPERAND_LIMIT: usize = 256;

    pub fn new(source: R, limits: DocumentLimits) -> Self {
        Self {
            lexer: Lexer::new(source, Self::READ_AHEAD_BYTES, limits.token_bytes.get()),
            limits,
            prefixes: BTreeMap::new(),
            lookahead: None,
            stage: Stage::Prefixes,
            stopped: false,
            class_expressions: None,
            blank_scope: None,
            axiom_operand_limit: NonZeroUsize::new(Self::DEFAULT_AXIOM_OPERAND_LIMIT).unwrap(),
        }
    }

    /// Enable complex class descriptions and data ranges in frame clauses
    /// with an explicit per-operand byte and depth budget. The property resolver receives expanded IRIs and
    /// confirms object and data roles, including declarations from imports.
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
    /// Clauses that emit an axiom for each item may contain more items.
    pub fn with_axiom_operand_limit(mut self, limit: NonZeroUsize) -> Self {
        self.axiom_operand_limit = limit;
        self
    }

    pub async fn next_event(&mut self) -> Result<Option<DocumentEvent>, ReadError> {
        if self.stopped {
            return Err(ReadError::Stopped);
        }
        if self.stage == Stage::Done {
            return Ok(None);
        }
        self.stopped = true;
        let event = self.event().await?;
        self.stopped = false;
        Ok(Some(event))
    }
}
