use std::{fmt, io};

use owl_structural_model::DeclarationLookupError;

use super::GrammarDeviation;
use crate::{ParseError, ReportedName, advice::Advice};

/// Manchester syntax, support, resource, or source failure.
///
/// Its text has no place: [`ReadFailure`](crate::ReadFailure), in which the
/// reader returns it, names the line and the byte.
#[derive(Debug)]
pub enum ReadError {
    Io(io::Error),
    Syntax {
        expected: &'static str,
        offset: usize,
    },
    /// A backslash before `character` in a string. Only `\"` and `\\` are
    /// allowed.
    StringEscape {
        character: char,
        offset: usize,
    },
    /// A character of a full IRI that has to be written with `%`, such as `[`.
    IriCharacter {
        character: char,
        offset: usize,
    },
    /// A keyword, such as `o`, where a name has to stand.
    KeywordAsName {
        keyword: String,
        offset: usize,
    },
    Unsupported {
        keyword: String,
        offset: usize,
    },
    /// A form that the OWL API writes and that is not in the W3C grammar.
    /// [`ManchesterReader::with_owl_api_forms`] reads it.
    ///
    /// [`ManchesterReader::with_owl_api_forms`]: crate::ManchesterReader::with_owl_api_forms
    OwlApiForm {
        construct: GrammarDeviation,
        offset: usize,
    },
    /// A word such as `Rule:` that is a prefixed name, because the document
    /// declares the prefix, and also starts a construct of the OWL API. A name
    /// has to be written in full here.
    AmbiguousKeyword {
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
    /// The grammar pre-defines `rdf:`, `rdfs:`, `owl:` and `xsd:`, so none of
    /// them can be declared for another namespace.
    StandardPrefix {
        name: String,
        /// The namespace that the document gives.
        namespace: Box<ReportedName>,
        /// The one that the prefix always has.
        standard: &'static str,
        offset: usize,
    },
    UnknownPrefix {
        name: String,
        offset: usize,
    },
    /// A key or property-list operand resolved to both object and data roles.
    AmbiguousPropertyRole {
        property: Box<ReportedName>,
        offset: usize,
    },
    /// A key or property-list operand resolved to neither role.
    UnresolvedPropertyRole {
        property: Box<ReportedName>,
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
    /// More than [`ManchesterReader::with_comments`] allows.
    ///
    /// [`ManchesterReader::with_comments`]: crate::ManchesterReader::with_comments
    CommentLimit {
        limit: usize,
        offset: usize,
    },
    /// The event takes more than `limit` bytes once names are expanded.
    EventLimit {
        limit: usize,
        offset: usize,
    },
    /// The declarations take more than
    /// [`ManchesterReader::declared_properties`] or
    /// [`ManchesterReader::summary`] may hold.
    ///
    /// [`ManchesterReader::summary`]: crate::ManchesterReader::summary
    /// [`ManchesterReader::declared_properties`]: crate::ManchesterReader::declared_properties
    DeclaredPropertiesLimit {
        limit: usize,
        offset: usize,
    },
    /// The context of [`ManchesterReader::with_declaration_context`] did not
    /// answer for the property at `offset`.
    ///
    /// [`ManchesterReader::with_declaration_context`]: crate::ManchesterReader::with_declaration_context
    DeclarationLookup {
        offset: usize,
        error: DeclarationLookupError,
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

impl ReadError {
    /// The error of a class operand that starts at `offset`.
    pub(super) fn class_operand(offset: usize, error: ParseError) -> Self {
        Self::event_limit(offset, &error).unwrap_or(Self::ClassExpression { offset, error })
    }

    /// The error of a data range that starts at `offset`.
    pub(super) fn data_range(offset: usize, error: ParseError) -> Self {
        Self::event_limit(offset, &error).unwrap_or(Self::DataRange { offset, error })
    }

    /// A `Prefix:` at `offset`, after `Ontology:`.
    pub(super) const fn late_prefix(offset: usize) -> Self {
        Self::Syntax {
            expected: "every `Prefix:` before `Ontology:`",
            offset,
        }
    }

    /// An operand shares the limit of its event.
    fn event_limit(start: usize, error: &ParseError) -> Option<Self> {
        match *error {
            ParseError::ExpandedLimit { limit, offset } => Some(Self::EventLimit {
                limit,
                offset: start + offset,
            }),
            _ => None,
        }
    }

    /// The document offset at which reading failed. `None` when the error
    /// says nothing about the document.
    pub(super) fn offset(&self) -> Option<usize> {
        match self {
            Self::Io(_) | Self::Stopped => None,
            Self::ClassExpression {
                error: ParseError::InvalidDepth,
                ..
            }
            | Self::DataRange {
                error: ParseError::InvalidDepth,
                ..
            } => None,
            Self::Syntax { offset, .. }
            | Self::StringEscape { offset, .. }
            | Self::IriCharacter { offset, .. }
            | Self::KeywordAsName { offset, .. }
            | Self::Unsupported { offset, .. }
            | Self::OwlApiForm { offset, .. }
            | Self::AmbiguousKeyword { offset, .. }
            | Self::Utf8 { offset }
            | Self::TokenLimit { offset, .. }
            | Self::PrefixLimit { offset, .. }
            | Self::PrefixDeclaration { offset }
            | Self::StandardPrefix { offset, .. }
            | Self::UnknownPrefix { offset, .. }
            | Self::AmbiguousPropertyRole { offset, .. }
            | Self::UnresolvedPropertyRole { offset, .. }
            | Self::AnnotationDepthLimit { offset, .. }
            | Self::AxiomOperandLimit { offset, .. }
            | Self::CommentLimit { offset, .. }
            | Self::EventLimit { offset, .. }
            | Self::DeclaredPropertiesLimit { offset, .. }
            | Self::DeclarationLookup { offset, .. } => Some(*offset),
            Self::DataRange { offset, error } | Self::ClassExpression { offset, error } => {
                Some(offset + error.offset().unwrap_or(0))
            }
        }
    }
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "Manchester input failed: {error}"),
            Self::Syntax { expected, .. } => write!(f, "expected {expected}"),
            Self::StringEscape { character, .. } => Advice::Escape(*character).fmt(f),
            Self::IriCharacter { character, .. } => Advice::IriCharacter(*character).fmt(f),
            Self::KeywordAsName { keyword, .. } => Advice::Keyword(keyword).fmt(f),
            Self::Unsupported { keyword, .. } => {
                write!(f, "unsupported Manchester production {keyword:?}")
            }
            Self::OwlApiForm { construct, .. } => write!(
                f,
                "not in the W3C grammar: {}; the OWL API writes this form, and \
                 ManchesterReader::with_owl_api_forms reads it",
                construct.describe()
            ),
            Self::AmbiguousKeyword { keyword, .. } => write!(
                f,
                "{keyword:?} is a name with a declared prefix and also starts a construct of \
                 the OWL API that is not supported; write the name as a full IRI"
            ),
            Self::Utf8 { .. } => f.write_str("invalid UTF-8 in token"),
            Self::TokenLimit { limit, .. } => {
                write!(f, "token or expanded IRI exceeds {limit} bytes")
            }
            Self::PrefixLimit { limit, .. } => {
                write!(f, "prefix exceeds the {limit}-declaration limit")
            }
            Self::PrefixDeclaration { .. } => {
                f.write_str("invalid, duplicate, or conflicting prefix declaration")
            }
            Self::StandardPrefix {
                name,
                namespace,
                standard,
                ..
            } => write!(
                f,
                "prefix `{name}:` always stands for <{standard}> and cannot be declared for \
                 {namespace}"
            ),
            Self::UnknownPrefix { name, .. } => write!(f, "undeclared prefix {name:?}"),
            Self::AmbiguousPropertyRole { property, .. } => write!(
                f,
                "both object and data roles confirmed for property {property}"
            ),
            Self::UnresolvedPropertyRole { property, .. } => {
                write!(f, "unresolved property role for {property}")
            }
            Self::AnnotationDepthLimit { limit, .. } => {
                write!(f, "annotation exceeds {limit} nesting levels")
            }
            Self::AxiomOperandLimit { limit, .. } => {
                write!(f, "construct exceeds {limit} operands")
            }
            Self::CommentLimit { limit, .. } => {
                write!(f, "comments that are held exceed {limit} bytes")
            }
            Self::EventLimit { limit, .. } => write!(f, "event exceeds {limit} bytes"),
            Self::DeclaredPropertiesLimit { limit, .. } => {
                write!(f, "declarations exceed {limit} bytes")
            }
            Self::DeclarationLookup { error, .. } => error.fmt(f),
            Self::DataRange { error, .. } => write!(f, "data range: {}", error.reason()),
            Self::ClassExpression { error, .. } => write!(f, "class operand: {}", error.reason()),
            Self::Stopped => f.write_str("reader stopped after a failed or cancelled event"),
        }
    }
}

/// The text contains that of the error below it, so `source` goes on with the
/// source of that error: a printed chain has each reason once.
impl std::error::Error for ReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => error.source(),
            Self::DeclarationLookup { error, .. } => error.inner().source(),
            Self::ClassExpression { error, .. } | Self::DataRange { error, .. } => error.source(),
            _ => None,
        }
    }
}
