use std::{collections::BTreeMap, fmt, io, num::NonZeroUsize};

use iri_rfc3987::Iri;
use owl_structural_model::{
    Annotation, AnnotationSubject, Axiom, ClassExpression, Entity, EntityKind, OntologyId,
};
use rdf_winnow::pn::is_pn_chars_base;
use tokio::io::AsyncRead;

use crate::{
    Limits, Name, NameRole, ParseError, data_range::datatype_keyword, frame_keyword,
    parse_class_expression, parse_class_expression_with_scope, reserved, standard_prefix,
    valid_local_name, valid_name, valid_short,
};

mod annotation;
mod lexer;
use lexer::{Kind, Lexer, Token};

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
            Self::ClassExpression { error, .. } => Some(error),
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
        entity: Entity,
        next: Option<FrameList>,
    },
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FrameList {
    Class(ClassClause),
    Annotations,
    AnnotationProperty(AnnotationPropertyClause),
}

impl FrameList {
    fn parse(kind: EntityKind, word: &str) -> Option<Self> {
        match (kind, word) {
            (_, "Annotations:") => Some(Self::Annotations),
            (EntityKind::Class, word) => ClassClause::parse(word).map(Self::Class),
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

type PropertyResolver = dyn FnMut(&Iri<String>, NameRole) -> bool + Send;

struct ClassExpressions {
    limits: Limits,
    blank_scope: Option<Iri<String>>,
    resolve_property: Box<PropertyResolver>,
}

/// Tokio pull reader for Manchester headers, annotations and supported frame clauses.
///
/// The reader uses fixed read-ahead and bounded token and prefix storage. It
/// leaves import resolution to the caller. Nested and anonymous ontology
/// annotations and unsupported frame clauses produce typed errors. Dropping
/// an in-flight call can consume input, so later calls refuse to resume.
pub struct ManchesterReader<R> {
    lexer: Lexer<R>,
    limits: DocumentLimits,
    prefixes: BTreeMap<String, Iri<String>>,
    lookahead: Option<Token>,
    stage: Stage,
    stopped: bool,
    class_expressions: Option<ClassExpressions>,
}

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    pub const READ_AHEAD_BYTES: usize = 8192;

    pub fn new(source: R, limits: DocumentLimits) -> Self {
        Self {
            lexer: Lexer::new(source, Self::READ_AHEAD_BYTES, limits.token_bytes.get()),
            limits,
            prefixes: BTreeMap::new(),
            lookahead: None,
            stage: Stage::Prefixes,
            stopped: false,
            class_expressions: None,
        }
    }

    /// Enable complex class-frame operands with an explicit per-operand byte
    /// and depth budget. The property resolver receives expanded IRIs and
    /// confirms object and data roles, including declarations from imports.
    /// A document scope enables anonymous individuals inside expressions.
    pub fn with_class_expressions(
        mut self,
        limits: Limits,
        blank_scope: Option<Iri<String>>,
        resolve_property: impl FnMut(&Iri<String>, NameRole) -> bool + Send + 'static,
    ) -> Self {
        self.class_expressions = Some(ClassExpressions {
            limits,
            blank_scope,
            resolve_property: Box::new(resolve_property),
        });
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
        if let Stage::OntologyAnnotations { next: true } = self.stage {
            return self.ontology_annotation().await;
        }
        if let Stage::Frame {
            entity,
            next: Some(clause),
        } = &self.stage
        {
            return self.frame_item(*clause, entity.clone()).await;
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
        match (keyword.as_str(), &self.stage) {
            ("Prefix:", Stage::Prefixes) => self.prefix().await,
            ("Ontology:", Stage::Prefixes) => self.ontology().await,
            ("Import:", Stage::Imports) => {
                let token = self.required("import IRI").await?;
                Ok(DocumentEvent::Import(self.resolve_iri(token)?))
            }
            (word, Stage::Imports | Stage::OntologyAnnotations { .. } | Stage::Frame { .. })
                if let Some(kind) = entity_kind(word) =>
            {
                self.declaration(kind).await
            }
            ("Annotations:", Stage::Imports | Stage::OntologyAnnotations { .. }) => {
                self.ontology_annotation().await
            }
            (word, Stage::Imports | Stage::OntologyAnnotations { .. } | Stage::Frame { .. })
                if miscellaneous(word) =>
            {
                Err(ReadError::Unsupported { keyword, offset })
            }
            (word, Stage::Frame { entity, .. })
                if let Some(list) = FrameList::parse(entity.kind(), word) =>
            {
                self.frame_item(list, entity.clone()).await
            }
            (word, Stage::Frame { entity, .. }) if frame_clause(entity.kind(), word) => {
                Err(ReadError::Unsupported { keyword, offset })
            }
            _ => Err(ReadError::Syntax {
                expected: self.stage.expected(),
                offset,
            }),
        }
    }

    async fn declaration(&mut self, kind: EntityKind) -> Result<DocumentEvent, ReadError> {
        let token = self.required("entity IRI").await?;
        let iri = match (&token.kind, kind) {
            (_, EntityKind::Datatype) => self.resolve_datatype(token)?,
            (Kind::Word(word), EntityKind::NamedIndividual)
                if word.strip_prefix("_:").is_some_and(valid_local_name) =>
            {
                return Err(ReadError::Unsupported {
                    keyword: "Individual:".to_owned(),
                    offset: token.offset,
                });
            }
            _ => self.resolve_iri(token)?,
        };
        let entity = Entity::new(kind, iri);
        self.stage = Stage::Frame {
            entity: entity.clone(),
            next: None,
        };
        Ok(DocumentEvent::Axiom(Box::new(Axiom::declaration(entity))))
    }

    async fn frame_item(
        &mut self,
        list: FrameList,
        entity: Entity,
    ) -> Result<DocumentEvent, ReadError> {
        if let FrameList::Class(clause) = list
            && self.class_expressions.is_some()
        {
            let (axiom, boundary) = self
                .complex_class_clause(clause, entity.iri().clone())
                .await?;
            let next = self
                .list_continues(boundary, Some(entity.kind()))?
                .then_some(list);
            self.stage = Stage::Frame { entity, next };
            return Ok(DocumentEvent::Axiom(Box::new(axiom)));
        }
        let subject = entity.iri().clone();
        let axiom = match list {
            FrameList::Class(clause) => self.class_clause(clause, subject).await?,
            FrameList::Annotations => {
                let (property, value) = self.annotation_item().await?;
                Axiom::annotation_assertion(property, AnnotationSubject::Iri(subject), value)
            }
            FrameList::AnnotationProperty(clause) => {
                self.annotation_property_clause(clause, subject).await?
            }
        };
        let boundary = self.lexer.next().await?;
        if let FrameList::Class(clause) = list
            && let Some(Token {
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
                keyword: clause.spelling().to_owned(),
                offset: *offset,
            });
        }
        let next = self
            .list_continues(boundary, Some(entity.kind()))?
            .then_some(list);
        self.stage = Stage::Frame { entity, next };
        Ok(DocumentEvent::Axiom(Box::new(axiom)))
    }

    async fn class_clause(
        &mut self,
        clause: ClassClause,
        subject: Iri<String>,
    ) -> Result<Axiom, ReadError> {
        let token = self.required("named class operand").await?;
        if matches!(&token.kind, Kind::OpenGroup | Kind::OpenEnumeration)
            || matches!(&token.kind, Kind::Word(word) if matches!(word.as_str(), "not" | "inverse" | "Annotations:"))
        {
            return Err(ReadError::Unsupported {
                keyword: clause.spelling().to_owned(),
                offset: token.offset,
            });
        }
        let subject = ClassExpression::named(subject);
        let object = ClassExpression::named(self.resolve_iri(token)?);
        Ok(clause.axiom(subject, object))
    }

    async fn complex_class_clause(
        &mut self,
        clause: ClassClause,
        subject: Iri<String>,
    ) -> Result<(Axiom, Option<Token>), ReadError> {
        let context = self
            .class_expressions
            .as_mut()
            .expect("complex operands enabled");
        let mut limits = context.limits;
        limits.iri_bytes = limits.iri_bytes.min(self.limits.token_bytes);
        let operand = self
            .lexer
            .class_operand(limits.input_bytes.get(), |word| {
                ontology_body(word) || frame_clause(EntityKind::Class, word)
            })
            .await?;
        if !operand.has_operand
            && matches!(&operand.boundary, Some(Token { kind: Kind::Word(word), .. }) if word == "Annotations:")
        {
            return Err(ReadError::Unsupported {
                keyword: clause.spelling().to_owned(),
                offset: operand.offset,
            });
        }
        let mut resolve = |name: Name<'_>, role: NameRole| {
            let iri = match name {
                Name::Full(iri) => iri.into(),
                Name::Short(short) => {
                    let (prefix, local) = short.split_once(':').unwrap_or(("", short));
                    let namespace = standard_prefix(prefix)
                        .or_else(|| self.prefixes.get(prefix).map(Iri::as_str))?;
                    let mut value = String::with_capacity(namespace.len() + local.len());
                    value.push_str(namespace);
                    value.push_str(local);
                    Iri::parse_owned(value).ok()?
                }
            };
            if matches!(role, NameRole::ObjectProperty | NameRole::DataProperty)
                && !(context.resolve_property)(&iri, role)
            {
                return None;
            }
            Some(iri)
        };
        let object = if let Some(scope) = &context.blank_scope {
            parse_class_expression_with_scope(&operand.source, limits, scope, &mut resolve)
        } else {
            parse_class_expression(&operand.source, limits, &mut resolve)
        }
        .map_err(|error| ReadError::ClassExpression {
            offset: operand.offset,
            error,
        })?;
        Ok((
            clause.axiom(ClassExpression::named(subject), object),
            operand.boundary,
        ))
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
            Self::Done => "end of document",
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
