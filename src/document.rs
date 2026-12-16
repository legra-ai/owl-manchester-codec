use std::{collections::BTreeMap, fmt, io, num::NonZeroUsize};

use iri_rfc3987::Iri;
use owl_structural_model::{
    Annotation, AnnotationSubject, Axiom, BlankNodeId, ClassExpression, Entity, EntityKind,
    Individual, OntologyId,
};
use rdf_winnow::pn::is_pn_chars_base;
use tokio::io::AsyncRead;

use crate::{
    Limits, Name, NameRole, ParseError, data_range::datatype_keyword, frame_keyword,
    parse_class_expression, parse_class_expression_with_scope, reserved, standard_prefix,
    valid_name, valid_short,
};

mod annotation;
mod individual;
use individual::IndividualRelation;
mod key;
mod property;
use property::{PropertyDescriptionClause, PropertyRelation};
mod lexer;
use lexer::{Kind, Lexer, Operand, Token};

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

/// Manchester syntax, support, resource, or source failure.
#[derive(Debug)]
pub enum ReadError {
    Io(io::Error),
    Syntax {
        expected: &'static str,
        offset: usize,
    },
    Unsupported {
        keyword: String,
        offset: usize,
    },
    Utf8 {
        offset: usize,
    },
    TokenLimit {
        limit: usize,
        offset: usize,
    },
    PrefixLimit {
        limit: usize,
        offset: usize,
    },
    PrefixDeclaration {
        offset: usize,
    },
    UnknownPrefix {
        name: String,
        offset: usize,
    },
    AmbiguousKeyProperty {
        offset: usize,
    },
    UnresolvedKeyProperty {
        offset: usize,
    },
    AnnotationDepthLimit {
        limit: usize,
        offset: usize,
    },
    AxiomOperandLimit {
        limit: usize,
        offset: usize,
    },
    DataRange {
        offset: usize,
        error: ParseError,
    },
    ClassExpression {
        /// Start of the original operand in the document. Embedded parser offsets are relative to this byte.
        offset: usize,
        error: ParseError,
    },
    Stopped,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "Manchester input failed: {error}"),
            Self::Syntax { expected, offset } => write!(f, "expected {expected} at byte {offset}"),
            Self::Unsupported { keyword, offset } => {
                write!(
                    f,
                    "unsupported Manchester production {keyword:?} at byte {offset}"
                )
            }
            Self::Utf8 { offset } => write!(f, "invalid UTF-8 in token at byte {offset}"),
            Self::TokenLimit { limit, offset } => {
                write!(
                    f,
                    "token or expanded IRI at byte {offset} exceeds {limit} bytes"
                )
            }
            Self::PrefixLimit { limit, offset } => {
                write!(
                    f,
                    "prefix at byte {offset} exceeds the {limit}-declaration limit"
                )
            }
            Self::PrefixDeclaration { offset } => {
                write!(
                    f,
                    "invalid, duplicate, or conflicting prefix declaration at byte {offset}"
                )
            }
            Self::UnknownPrefix { name, offset } => {
                write!(f, "undeclared prefix {name:?} at byte {offset}")
            }
            Self::AmbiguousKeyProperty { offset } => {
                write!(
                    f,
                    "both object and data roles confirmed for key property at byte {offset}"
                )
            }
            Self::UnresolvedKeyProperty { offset } => {
                write!(f, "unresolved key property role at byte {offset}")
            }
            Self::AnnotationDepthLimit { limit, offset } => {
                write!(
                    f,
                    "annotation at byte {offset} exceeds {limit} nesting levels"
                )
            }
            Self::AxiomOperandLimit { limit, offset } => {
                write!(f, "construct at byte {offset} exceeds {limit} operands")
            }
            Self::DataRange { offset, error } => {
                write!(f, "data range starting at document byte {offset}: {error}")
            }
            Self::ClassExpression { offset, error } => {
                write!(
                    f,
                    "class operand starting at document byte {offset}: {error}"
                )
            }
            Self::Stopped => f.write_str("reader stopped after a failed or cancelled event"),
        }
    }
}

impl std::error::Error for ReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::ClassExpression { error, .. } | Self::DataRange { error, .. } => Some(error),
            _ => None,
        }
    }
}

#[derive(PartialEq, Eq)]
enum Stage {
    Prefixes,
    Imports,
    OntologyAnnotations {
        next: bool,
    },
    Frame {
        subject: FrameSubject,
        next: Option<FrameList>,
        datatype_defined: bool,
    },
    Miscellaneous,
    Done,
}

#[derive(Clone, PartialEq, Eq)]
enum FrameSubject {
    Named(Entity),
    Anonymous(BlankNodeId),
}

impl FrameSubject {
    fn kind(&self) -> EntityKind {
        match self {
            Self::Named(entity) => entity.kind(),
            // Both forms use the individual-frame clause grammar.
            Self::Anonymous(_) => EntityKind::NamedIndividual,
        }
    }

    fn entity(&self) -> &Entity {
        match self {
            Self::Named(entity) => entity,
            Self::Anonymous(_) => unreachable!("a non-individual frame has a named entity"),
        }
    }

    fn individual(&self) -> Individual {
        match self {
            Self::Named(entity) => Individual::named(entity.iri().clone()),
            Self::Anonymous(blank) => Individual::anonymous(blank.clone()),
        }
    }

    fn annotation_subject(&self) -> AnnotationSubject {
        match self {
            Self::Named(entity) => AnnotationSubject::Iri(entity.iri().clone()),
            Self::Anonymous(blank) => AnnotationSubject::AnonymousIndividual(blank.clone()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FrameList {
    Class(ClassClause),
    Annotations,
    AnnotationProperty(AnnotationPropertyClause),
    PropertyDescription(PropertyDescriptionClause),
    PropertyRelation(PropertyRelation),
    PropertyCharacteristic,
    IndividualType,
    IndividualFact,
    IndividualRelation(IndividualRelation),
}

impl FrameList {
    fn parse(kind: EntityKind, word: &str) -> Option<Self> {
        match (kind, word) {
            (_, "Annotations:") => Some(Self::Annotations),
            (EntityKind::NamedIndividual, "Types:") => Some(Self::IndividualType),
            (EntityKind::NamedIndividual, "Facts:") => Some(Self::IndividualFact),
            (EntityKind::NamedIndividual, "SameAs:") => {
                Some(Self::IndividualRelation(IndividualRelation::Same))
            }
            (EntityKind::NamedIndividual, "DifferentFrom:") => {
                Some(Self::IndividualRelation(IndividualRelation::Different))
            }
            (EntityKind::Class, word) => ClassClause::parse(word).map(Self::Class),
            (EntityKind::ObjectProperty, "Domain:") => Some(Self::PropertyDescription(
                PropertyDescriptionClause::ObjectDomain,
            )),
            (EntityKind::ObjectProperty, "Range:") => Some(Self::PropertyDescription(
                PropertyDescriptionClause::ObjectRange,
            )),
            (EntityKind::DataProperty, "Domain:") => Some(Self::PropertyDescription(
                PropertyDescriptionClause::DataDomain,
            )),
            (EntityKind::DataProperty, "Range:") => Some(Self::PropertyDescription(
                PropertyDescriptionClause::DataRange,
            )),
            (EntityKind::ObjectProperty | EntityKind::DataProperty, "SubPropertyOf:") => {
                Some(Self::PropertyRelation(PropertyRelation::SubPropertyOf))
            }
            (EntityKind::ObjectProperty | EntityKind::DataProperty, "EquivalentTo:") => {
                Some(Self::PropertyRelation(PropertyRelation::EquivalentTo))
            }
            (EntityKind::ObjectProperty | EntityKind::DataProperty, "DisjointWith:") => {
                Some(Self::PropertyRelation(PropertyRelation::DisjointWith))
            }
            (EntityKind::ObjectProperty, "InverseOf:") => {
                Some(Self::PropertyRelation(PropertyRelation::InverseOf))
            }
            (EntityKind::ObjectProperty | EntityKind::DataProperty, "Characteristics:") => {
                Some(Self::PropertyCharacteristic)
            }
            (EntityKind::AnnotationProperty, "Domain:") => {
                Some(Self::AnnotationProperty(AnnotationPropertyClause::Domain))
            }
            (EntityKind::AnnotationProperty, "Range:") => {
                Some(Self::AnnotationProperty(AnnotationPropertyClause::Range))
            }
            (EntityKind::AnnotationProperty, "SubPropertyOf:") => Some(Self::AnnotationProperty(
                AnnotationPropertyClause::SubPropertyOf,
            )),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AnnotationPropertyClause {
    Domain,
    Range,
    SubPropertyOf,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClassClause {
    SubClassOf,
    EquivalentTo,
    DisjointWith,
}

impl ClassClause {
    fn parse(word: &str) -> Option<Self> {
        match word {
            "SubClassOf:" => Some(Self::SubClassOf),
            "EquivalentTo:" => Some(Self::EquivalentTo),
            "DisjointWith:" => Some(Self::DisjointWith),
            _ => None,
        }
    }

    fn axiom(self, subject: ClassExpression, object: ClassExpression) -> Axiom {
        match self {
            Self::SubClassOf => Axiom::sub_class_of(subject, object),
            Self::EquivalentTo => Axiom::equivalent_classes(vec![subject, object])
                .expect("binary Manchester clause supplies two operands"),
            Self::DisjointWith => Axiom::disjoint_classes(vec![subject, object])
                .expect("binary Manchester clause supplies two operands"),
        }
    }

    fn spelling(self) -> &'static str {
        match self {
            Self::SubClassOf => "SubClassOf:",
            Self::EquivalentTo => "EquivalentTo:",
            Self::DisjointWith => "DisjointWith:",
        }
    }
}

enum WholeClassAxiom {
    DisjointUnion(Iri<String>),
    EquivalentClasses,
    DisjointClasses,
}

impl WholeClassAxiom {
    fn spelling(&self) -> &'static str {
        match self {
            Self::DisjointUnion(_) => "DisjointUnionOf:",
            Self::EquivalentClasses => "EquivalentClasses:",
            Self::DisjointClasses => "DisjointClasses:",
        }
    }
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

    async fn event(&mut self) -> Result<DocumentEvent, ReadError> {
        loop {
            if let Stage::OntologyAnnotations { next: true } = self.stage {
                return self.ontology_annotation().await;
            }
            if let Stage::Frame {
                subject,
                next: Some(clause),
                ..
            } = &self.stage
            {
                return self.frame_item(*clause, subject.clone()).await;
            }
            let token = match self.lookahead.take() {
                Some(token) => Some(token),
                None => self.lexer.next().await?,
            };
            let Some(Token {
                kind: Kind::Word(keyword),
                offset,
            }) = token
            else {
                if token.is_none() && self.stage != Stage::Prefixes {
                    self.stage = Stage::Done;
                    return Ok(DocumentEvent::End);
                }
                return Err(ReadError::Syntax {
                    expected: self.stage.expected(),
                    offset: token.map_or_else(|| self.lexer.offset(), |token| token.offset),
                });
            };
            if matches!(
                self.stage,
                Stage::Imports
                    | Stage::OntologyAnnotations { .. }
                    | Stage::Frame { .. }
                    | Stage::Miscellaneous
            ) && let Some(kind) = entity_kind(&keyword)
            {
                if let Some(event) = self.frame_start(kind).await? {
                    return Ok(event);
                }
                continue;
            }
            return self.dispatch_event(keyword, offset).await;
        }
    }

    async fn dispatch_event(
        &mut self,
        keyword: String,
        offset: usize,
    ) -> Result<DocumentEvent, ReadError> {
        match (keyword.as_str(), &self.stage) {
            ("Prefix:", Stage::Prefixes) => self.prefix().await,
            ("Ontology:", Stage::Prefixes) => self.ontology().await,
            ("Import:", Stage::Imports) => {
                let token = self.required("import IRI").await?;
                Ok(DocumentEvent::Import(self.resolve_iri(token)?))
            }
            ("SubPropertyChain:", Stage::Frame { subject, .. })
                if subject.kind() == EntityKind::ObjectProperty =>
            {
                self.property_chain(subject.entity().iri().clone(), offset)
                    .await
            }
            (
                "EquivalentTo:",
                Stage::Frame {
                    subject,
                    datatype_defined,
                    ..
                },
            ) if subject.kind() == EntityKind::Datatype => {
                if *datatype_defined {
                    return Err(ReadError::Syntax {
                        expected: "at most one EquivalentTo: clause per datatype frame",
                        offset,
                    });
                }
                self.datatype_definition(subject.entity().iri().clone())
                    .await
            }
            ("HasKey:", Stage::Frame { subject, .. }) if subject.kind() == EntityKind::Class => {
                self.has_key(subject.entity().iri().clone(), offset).await
            }
            ("DisjointUnionOf:", Stage::Frame { subject, .. })
                if subject.kind() == EntityKind::Class =>
            {
                self.whole_class_axiom(
                    WholeClassAxiom::DisjointUnion(subject.entity().iri().clone()),
                    offset,
                )
                .await
            }
            (
                "EquivalentClasses:",
                Stage::Imports
                | Stage::OntologyAnnotations { .. }
                | Stage::Frame { .. }
                | Stage::Miscellaneous,
            ) => {
                self.whole_class_axiom(WholeClassAxiom::EquivalentClasses, offset)
                    .await
            }
            (
                "DisjointClasses:",
                Stage::Imports
                | Stage::OntologyAnnotations { .. }
                | Stage::Frame { .. }
                | Stage::Miscellaneous,
            ) => {
                self.whole_class_axiom(WholeClassAxiom::DisjointClasses, offset)
                    .await
            }
            ("Annotations:", Stage::Imports | Stage::OntologyAnnotations { .. }) => {
                self.ontology_annotation().await
            }
            (
                word,
                Stage::Imports
                | Stage::OntologyAnnotations { .. }
                | Stage::Frame { .. }
                | Stage::Miscellaneous,
            ) if let Some(relation) = IndividualRelation::miscellaneous(word) => {
                self.whole_individual_relation(relation, offset).await
            }
            (
                word,
                Stage::Imports
                | Stage::OntologyAnnotations { .. }
                | Stage::Frame { .. }
                | Stage::Miscellaneous,
            ) if miscellaneous(word) => Err(ReadError::Unsupported { keyword, offset }),
            (word, Stage::Frame { subject, .. })
                if let Some(list) = FrameList::parse(subject.kind(), word) =>
            {
                self.frame_item(list, subject.clone()).await
            }
            (word, Stage::Frame { subject, .. }) if frame_clause(subject.kind(), word) => {
                Err(ReadError::Unsupported { keyword, offset })
            }
            _ => Err(ReadError::Syntax {
                expected: self.stage.expected(),
                offset,
            }),
        }
    }

    async fn frame_start(&mut self, kind: EntityKind) -> Result<Option<DocumentEvent>, ReadError> {
        let token = self.required("frame subject").await?;
        let subject = match kind {
            EntityKind::NamedIndividual => match self.resolve_individual(token, "Individual:")? {
                Individual::Named(iri) => FrameSubject::Named(Entity::new(kind, iri)),
                Individual::Anonymous(blank) => FrameSubject::Anonymous(blank),
            },
            EntityKind::Datatype => {
                FrameSubject::Named(Entity::new(kind, self.resolve_datatype(token)?))
            }
            _ => FrameSubject::Named(Entity::new(kind, self.resolve_iri(token)?)),
        };
        let declaration = match &subject {
            FrameSubject::Named(entity) => Some(DocumentEvent::Axiom(Box::new(
                Axiom::declaration(entity.clone()),
            ))),
            FrameSubject::Anonymous(_) => None,
        };
        self.stage = Stage::Frame {
            subject,
            next: None,
            datatype_defined: false,
        };
        Ok(declaration)
    }

    async fn frame_item(
        &mut self,
        list: FrameList,
        subject: FrameSubject,
    ) -> Result<DocumentEvent, ReadError> {
        let kind = Some(subject.kind());
        let (axiom, boundary) = match list {
            FrameList::Class(clause) => {
                let (object, boundary) = self.class_operand(clause.spelling(), kind).await?;
                (
                    clause.axiom(
                        ClassExpression::named(subject.entity().iri().clone()),
                        object,
                    ),
                    boundary,
                )
            }
            FrameList::PropertyDescription(clause) => {
                self.property_description(clause, subject.entity().iri().clone())
                    .await?
            }
            FrameList::PropertyRelation(relation) => {
                let axiom = self.property_relation(relation, subject.entity()).await?;
                (axiom, self.lexer.next().await?)
            }
            FrameList::PropertyCharacteristic => {
                self.property_characteristic(subject.entity()).await?
            }
            FrameList::IndividualType => self.individual_type(subject.individual()).await?,
            FrameList::IndividualFact => self.individual_fact(subject.individual()).await?,
            FrameList::IndividualRelation(relation) => {
                self.individual_relation(relation, subject.individual())
                    .await?
            }
            FrameList::Annotations => {
                let annotation = self.annotation_item(&mut 0).await?;
                let axiom = Axiom::annotation_assertion(
                    annotation.property,
                    subject.annotation_subject(),
                    annotation.value,
                )
                .with_annotations(annotation.annotations);
                (axiom, self.lexer.next().await?)
            }
            FrameList::AnnotationProperty(clause) => {
                let axiom = self
                    .annotation_property_clause(clause, subject.entity().iri().clone())
                    .await?;
                (axiom, self.lexer.next().await?)
            }
        };
        let next = self.list_continues(boundary, kind)?.then_some(list);
        let Stage::Frame { next: pending, .. } = &mut self.stage else {
            unreachable!("frame item requires an active frame");
        };
        *pending = next;
        Ok(DocumentEvent::Axiom(Box::new(axiom)))
    }

    async fn whole_class_axiom(
        &mut self,
        form: WholeClassAxiom,
        offset: usize,
    ) -> Result<DocumentEvent, ReadError> {
        let frame = matches!(&form, WholeClassAxiom::DisjointUnion(_)).then_some(EntityKind::Class);
        let limit = self.axiom_operand_limit.get();
        let mut operands = Vec::new();
        loop {
            if operands.len() == limit {
                return Err(ReadError::AxiomOperandLimit { limit, offset });
            }
            let (operand, boundary) = self.class_operand(form.spelling(), frame).await?;
            operands.push(operand);
            if !self.list_continues(boundary, frame)? {
                break;
            }
        }
        if operands.len() < 2 {
            return Err(ReadError::Syntax {
                expected: "at least two class operands",
                offset,
            });
        }
        let axiom = match form {
            WholeClassAxiom::DisjointUnion(class) => Axiom::disjoint_union(class, operands),
            WholeClassAxiom::EquivalentClasses => Axiom::equivalent_classes(operands),
            WholeClassAxiom::DisjointClasses => Axiom::disjoint_classes(operands),
        }
        .expect("a checked whole-class list contains at least two source operands");
        // A miscellaneous axiom ends the previous frame. A disjoint union is
        // a class-frame clause, so later clauses keep the same subject.
        if frame.is_none() {
            self.stage = Stage::Miscellaneous;
        }
        Ok(DocumentEvent::Axiom(Box::new(axiom)))
    }

    async fn class_operand(
        &mut self,
        keyword: &'static str,
        frame: Option<EntityKind>,
    ) -> Result<(ClassExpression, Option<Token>), ReadError> {
        if self.class_expressions.is_some() {
            return self.complex_class_operand(keyword, frame).await;
        }
        let token = self.required("named class operand").await?;
        if matches!(&token.kind, Kind::OpenGroup | Kind::OpenEnumeration)
            || matches!(&token.kind, Kind::Word(word) if matches!(word.as_str(), "not" | "inverse" | "Annotations:"))
        {
            return Err(ReadError::Unsupported {
                keyword: keyword.to_owned(),
                offset: token.offset,
            });
        }
        let object = ClassExpression::named(self.resolve_iri(token)?);
        let boundary = self.lexer.next().await?;
        if let Some(Token {
            kind: Kind::Word(word),
            offset,
        }) = &boundary
            && matches!(
                word.as_str(),
                "and"
                    | "or"
                    | "that"
                    | "some"
                    | "only"
                    | "min"
                    | "max"
                    | "exactly"
                    | "value"
                    | "Self"
            )
        {
            // A named IRI at the start of a complex expression does not
            // constitute a complete operand.
            return Err(ReadError::Unsupported {
                keyword: keyword.to_owned(),
                offset: *offset,
            });
        }
        Ok((object, boundary))
    }

    async fn complex_class_operand(
        &mut self,
        keyword: &'static str,
        frame: Option<EntityKind>,
    ) -> Result<(ClassExpression, Option<Token>), ReadError> {
        let (operand, limits) = self.capture_expression_operand(keyword, frame).await?;
        let ClassExpressions {
            resolve_property, ..
        } = self
            .class_expressions
            .as_mut()
            .expect("complex operands enabled");
        let mut resolve = |name: Name<'_>, role: NameRole| {
            let iri = resolve_document_name(&self.prefixes, name)?;
            if matches!(role, NameRole::ObjectProperty | NameRole::DataProperty)
                && !resolve_property(&iri, role)
            {
                return None;
            }
            Some(iri)
        };
        let object = if let Some(scope) = &self.blank_scope {
            parse_class_expression_with_scope(&operand.source, limits, scope, &mut resolve)
        } else {
            parse_class_expression(&operand.source, limits, &mut resolve)
        }
        .map_err(|error| ReadError::ClassExpression {
            offset: operand.offset,
            error,
        })?;
        Ok((object, operand.boundary))
    }

    async fn capture_expression_operand(
        &mut self,
        keyword: &'static str,
        frame: Option<EntityKind>,
    ) -> Result<(Operand, Limits), ReadError> {
        let mut limits = self
            .class_expressions
            .as_ref()
            .expect("complex operands enabled")
            .limits;
        limits.iri_bytes = limits.iri_bytes.min(self.limits.token_bytes);
        let operand = self
            .lexer
            .class_operand(limits.input_bytes.get(), |word| {
                ontology_body(word) || frame.is_some_and(|kind| frame_clause(kind, word))
            })
            .await?;
        if !operand.has_operand
            && matches!(&operand.boundary, Some(Token { kind: Kind::Word(word), .. }) if word == "Annotations:")
        {
            return Err(ReadError::Unsupported {
                keyword: keyword.to_owned(),
                offset: operand.offset,
            });
        }
        Ok((operand, limits))
    }

    async fn annotation_property_clause(
        &mut self,
        clause: AnnotationPropertyClause,
        subject: Iri<String>,
    ) -> Result<Axiom, ReadError> {
        let token = self.required("annotation property clause IRI").await?;
        if matches!(&token.kind, Kind::Word(word) if word == "Annotations:") {
            return Err(ReadError::Unsupported {
                keyword: "annotated annotation property clause".to_owned(),
                offset: token.offset,
            });
        }
        let target = self.resolve_iri(token)?;
        Ok(match clause {
            AnnotationPropertyClause::Domain => Axiom::annotation_property_domain(subject, target),
            AnnotationPropertyClause::Range => Axiom::annotation_property_range(subject, target),
            AnnotationPropertyClause::SubPropertyOf => {
                Axiom::sub_annotation_property_of(subject, target)
            }
        })
    }

    fn list_continues(
        &mut self,
        boundary: Option<Token>,
        frame: Option<EntityKind>,
    ) -> Result<bool, ReadError> {
        match boundary {
            None => Ok(false),
            Some(Token {
                kind: Kind::Comma, ..
            }) => Ok(true),
            Some(Token {
                kind: Kind::Word(word),
                offset,
            }) if ontology_body(&word) || frame.is_some_and(|kind| frame_clause(kind, &word)) => {
                self.lookahead = Some(Token {
                    kind: Kind::Word(word),
                    offset,
                });
                Ok(false)
            }
            Some(token) => Err(ReadError::Syntax {
                expected: "comma, next clause or frame, or end of document",
                offset: token.offset,
            }),
        }
    }

    async fn required(&mut self, expected: &'static str) -> Result<Token, ReadError> {
        self.lexer.next().await?.ok_or_else(|| ReadError::Syntax {
            expected,
            offset: self.lexer.offset(),
        })
    }

    async fn prefix(&mut self) -> Result<DocumentEvent, ReadError> {
        let token = self.required("prefix name").await?;
        let offset = token.offset;
        let Kind::Word(word) = token.kind else {
            return Err(ReadError::PrefixDeclaration { offset });
        };
        let Some(name) = word.strip_suffix(':') else {
            return Err(ReadError::PrefixDeclaration { offset });
        };
        if (!name.is_empty()
            && (reserved(name) || frame_keyword(name) || !valid_name(name, is_pn_chars_base)))
            || self.prefixes.contains_key(name)
        {
            return Err(ReadError::PrefixDeclaration { offset });
        }
        if self.prefixes.len() == self.limits.prefixes {
            return Err(ReadError::PrefixLimit {
                limit: self.limits.prefixes,
                offset,
            });
        }
        let token = self.required("full namespace IRI").await?;
        let Kind::FullIri(value) = token.kind else {
            return Err(ReadError::Syntax {
                expected: "full namespace IRI",
                offset: token.offset,
            });
        };
        let namespace = self.full_iri(value, token.offset)?;
        if standard_prefix(name).is_some_and(|fixed| fixed != namespace.as_str()) {
            return Err(ReadError::PrefixDeclaration { offset });
        }
        let name = name.to_owned();
        self.prefixes.insert(name.clone(), namespace.clone());
        Ok(DocumentEvent::Prefix { name, namespace })
    }

    async fn ontology(&mut self) -> Result<DocumentEvent, ReadError> {
        let ontology = self.optional_iri().await?;
        let identity = match ontology {
            Some(ontology) => match self.optional_iri().await? {
                Some(version) => OntologyId::versioned(ontology, version),
                None => OntologyId::named(ontology),
            },
            None => OntologyId::anonymous(),
        };
        self.stage = Stage::Imports;
        Ok(DocumentEvent::Ontology(identity))
    }

    async fn optional_iri(&mut self) -> Result<Option<Iri<String>>, ReadError> {
        let Some(token) = self.lexer.next().await? else {
            return Ok(None);
        };
        if let Kind::Word(word) = &token.kind
            && (matches!(word.as_str(), "Import:" | "Ontology:" | "Prefix:") || ontology_body(word))
        {
            self.lookahead = Some(token);
            return Ok(None);
        }
        self.resolve_iri(token).map(Some)
    }

    fn resolve_datatype(&self, token: Token) -> Result<Iri<String>, ReadError> {
        if let Kind::Word(word) = &token.kind
            && let Some(datatype) = datatype_keyword(word)
        {
            self.check_iri_limit(datatype.as_str().len(), token.offset)?;
            self.full_iri(datatype.as_str().to_owned(), token.offset)
        } else {
            self.resolve_iri(token)
        }
    }

    fn resolve_iri(&self, token: Token) -> Result<Iri<String>, ReadError> {
        let offset = token.offset;
        match token.kind {
            Kind::FullIri(value) => self.full_iri(value, offset),
            Kind::Word(word) if !reserved(&word) && valid_short(&word) => {
                let (prefix, local) = word.split_once(':').unwrap_or(("", &word));
                let namespace = standard_prefix(prefix)
                    .or_else(|| self.prefixes.get(prefix).map(Iri::as_str))
                    .ok_or_else(|| ReadError::UnknownPrefix {
                        name: prefix.to_owned(),
                        offset,
                    })?;
                let length = namespace.len().saturating_add(local.len());
                self.check_iri_limit(length, offset)?;
                let mut full = String::with_capacity(length);
                full.push_str(namespace);
                full.push_str(local);
                self.full_iri(full, offset)
            }
            _ => Err(ReadError::Syntax {
                expected: "Manchester IRI",
                offset,
            }),
        }
    }

    fn check_iri_limit(&self, length: usize, offset: usize) -> Result<(), ReadError> {
        let limit = self.limits.token_bytes.get();
        if length > limit {
            return Err(ReadError::TokenLimit { limit, offset });
        }
        Ok(())
    }

    fn full_iri(&self, value: String, offset: usize) -> Result<Iri<String>, ReadError> {
        Iri::parse_owned(value).map_err(|_| ReadError::Syntax {
            expected: "absolute RFC 3987 IRI",
            offset,
        })
    }
}

impl Stage {
    fn expected(&self) -> &'static str {
        match self {
            Self::Prefixes => "Prefix: or Ontology:",
            Self::Imports => "Import:, Annotations:, ontology frame, or end of document",
            Self::OntologyAnnotations { .. } => "Annotations:, ontology frame, or end of document",
            Self::Frame { .. } => "frame clause, ontology frame, or end of document",
            Self::Miscellaneous => "ontology frame, miscellaneous axiom, or end of document",
            Self::Done => "end of document",
        }
    }
}

fn resolve_document_name(
    prefixes: &BTreeMap<String, Iri<String>>,
    name: Name<'_>,
) -> Option<Iri<String>> {
    match name {
        Name::Full(iri) => Some(iri.into()),
        Name::Short(short) => {
            let (prefix, local) = short.split_once(':').unwrap_or(("", short));
            let namespace =
                standard_prefix(prefix).or_else(|| prefixes.get(prefix).map(Iri::as_str))?;
            let mut value = String::with_capacity(namespace.len() + local.len());
            value.push_str(namespace);
            value.push_str(local);
            Iri::parse_owned(value).ok()
        }
    }
}

fn ontology_body(word: &str) -> bool {
    word == "Annotations:" || entity_kind(word).is_some() || miscellaneous(word)
}

fn entity_kind(word: &str) -> Option<EntityKind> {
    match word {
        "Datatype:" => Some(EntityKind::Datatype),
        "Class:" => Some(EntityKind::Class),
        "ObjectProperty:" => Some(EntityKind::ObjectProperty),
        "DataProperty:" => Some(EntityKind::DataProperty),
        "AnnotationProperty:" => Some(EntityKind::AnnotationProperty),
        "Individual:" => Some(EntityKind::NamedIndividual),
        _ => None,
    }
}

fn miscellaneous(word: &str) -> bool {
    matches!(
        word,
        "EquivalentClasses:"
            | "DisjointClasses:"
            | "EquivalentProperties:"
            | "DisjointProperties:"
            | "SameIndividual:"
            | "DifferentIndividuals:"
    )
}

fn frame_clause(kind: EntityKind, word: &str) -> bool {
    if word == "Annotations:" {
        return true;
    }
    match kind {
        EntityKind::Datatype => word == "EquivalentTo:",
        EntityKind::Class => matches!(
            word,
            "SubClassOf:" | "EquivalentTo:" | "DisjointWith:" | "DisjointUnionOf:" | "HasKey:"
        ),
        EntityKind::ObjectProperty => matches!(
            word,
            "Domain:"
                | "Range:"
                | "Characteristics:"
                | "SubPropertyOf:"
                | "EquivalentTo:"
                | "DisjointWith:"
                | "InverseOf:"
                | "SubPropertyChain:"
        ),
        EntityKind::DataProperty => matches!(
            word,
            "Domain:"
                | "Range:"
                | "Characteristics:"
                | "SubPropertyOf:"
                | "EquivalentTo:"
                | "DisjointWith:"
        ),
        EntityKind::AnnotationProperty => matches!(word, "Domain:" | "Range:" | "SubPropertyOf:"),
        EntityKind::NamedIndividual => {
            matches!(word, "Types:" | "Facts:" | "SameAs:" | "DifferentFrom:")
        }
    }
}
