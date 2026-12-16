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
