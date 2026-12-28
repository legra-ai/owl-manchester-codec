use std::{fmt, io};

use crate::ParseError;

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
    /// A key or property-list operand resolved to both object and data roles.
    AmbiguousPropertyRole {
        offset: usize,
    },
    /// A key or property-list operand resolved to neither role.
    UnresolvedPropertyRole {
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
    /// The declared properties take more than
    /// [`ManchesterReader::declared_properties`] may hold.
    ///
    /// [`ManchesterReader::declared_properties`]: crate::ManchesterReader::declared_properties
    DeclaredPropertiesLimit {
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

impl ReadError {
    /// The error of a class operand that starts at `offset`.
    pub(super) fn class_operand(offset: usize, error: ParseError) -> Self {
        Self::event_limit(offset, &error).unwrap_or(Self::ClassExpression { offset, error })
    }

    /// The error of a data range that starts at `offset`.
    pub(super) fn data_range(offset: usize, error: ParseError) -> Self {
        Self::event_limit(offset, &error).unwrap_or(Self::DataRange { offset, error })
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
            | Self::Unsupported { offset, .. }
            | Self::Utf8 { offset }
            | Self::TokenLimit { offset, .. }
            | Self::PrefixLimit { offset, .. }
            | Self::PrefixDeclaration { offset }
            | Self::UnknownPrefix { offset, .. }
            | Self::AmbiguousPropertyRole { offset }
            | Self::UnresolvedPropertyRole { offset }
            | Self::AnnotationDepthLimit { offset, .. }
            | Self::AxiomOperandLimit { offset, .. }
            | Self::CommentLimit { offset, .. }
            | Self::EventLimit { offset, .. }
            | Self::DeclaredPropertiesLimit { offset, .. } => Some(*offset),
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
            Self::AmbiguousPropertyRole { offset } => {
                write!(
                    f,
                    "both object and data roles confirmed for property at byte {offset}"
                )
            }
            Self::UnresolvedPropertyRole { offset } => {
                write!(f, "unresolved property role at byte {offset}")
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
            Self::CommentLimit { limit, offset } => write!(
                f,
                "comments that are held exceed {limit} bytes at byte {offset}"
            ),
            Self::EventLimit { limit, offset } => {
                write!(f, "event exceeds {limit} bytes at byte {offset}")
            }
            Self::DeclaredPropertiesLimit { limit, offset } => write!(
                f,
                "declared properties exceed {limit} bytes at byte {offset}"
            ),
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
