use std::fmt;

use iri_rfc3987::Iri;
use owl_structural_model::StructuralModelError;

use crate::{Limits, NameRole, ReportedName, advice::Advice};

/// Parse failures carry source byte offsets where applicable.
#[derive(Debug)]
pub enum ParseError {
    InputLimit {
        limit: usize,
    },
    IriLimit {
        limit: usize,
        offset: usize,
    },
    InvalidDepth,
    DepthLimit {
        limit: usize,
        offset: usize,
    },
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
        offset: usize,
    },
    /// The resolver of names gave no IRI for `name` in this role.
    Unresolved {
        name: Box<ReportedName>,
        role: NameRole,
        offset: usize,
    },
    /// Both an object and a data property.
    AmbiguousProperty {
        property: Box<ReportedName>,
        offset: usize,
    },
    /// Neither an object nor a data property, as far as is known.
    UnresolvedProperty {
        property: Box<ReportedName>,
        offset: usize,
    },
    ResolutionMismatch {
        offset: usize,
    },
    /// The names, literals and nested expressions take more than `limit`
    /// bytes once names are resolved.
    ExpandedLimit {
        limit: usize,
        offset: usize,
    },
    Structure(StructuralModelError),
}

impl ParseError {
    /// The same error with the full IRI of its name, if `expand` gives it.
    #[cold]
    pub(crate) fn with_full_name(
        mut self,
        expand: impl FnOnce(&str) -> Option<Iri<String>>,
    ) -> Self {
        if let Self::Unresolved { name, .. }
        | Self::AmbiguousProperty { property: name, .. }
        | Self::UnresolvedProperty { property: name, .. } = &mut self
        {
            name.expand(expand);
        }
        self
    }

    /// The byte of the input at which parsing failed, if the error is about
    /// one place. `DocumentPosition::START.after(&input.as_bytes()[..offset])`
    /// tells its line.
    #[must_use]
    pub const fn offset(&self) -> Option<usize> {
        match self {
            Self::IriLimit { offset, .. }
            | Self::DepthLimit { offset, .. }
            | Self::Syntax { offset, .. }
            | Self::StringEscape { offset, .. }
            | Self::IriCharacter { offset, .. }
            | Self::KeywordAsName { offset, .. }
            | Self::Unsupported { offset }
            | Self::Unresolved { offset, .. }
            | Self::AmbiguousProperty { offset, .. }
            | Self::UnresolvedProperty { offset, .. }
            | Self::ResolutionMismatch { offset }
            | Self::ExpandedLimit { offset, .. } => Some(*offset),
            Self::InputLimit { .. } | Self::InvalidDepth | Self::Structure(_) => None,
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.reason().fmt(f)?;
        match self.offset() {
            Some(offset) => write!(f, " at byte {offset}"),
            None => Ok(()),
        }
    }
}

/// The text of an error without its place, for an error that names a place in
/// a larger document.
pub(crate) struct Reason<'a>(&'a ParseError);

impl ParseError {
    pub(crate) const fn reason(&self) -> Reason<'_> {
        Reason(self)
    }
}

impl fmt::Display for Reason<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            ParseError::InputLimit { limit } => write!(f, "expression exceeds {limit} bytes"),
            ParseError::IriLimit { limit, .. } => write!(f, "IRI exceeds {limit} bytes"),
            ParseError::InvalidDepth => {
                write!(f, "nesting limit must be at most {}", Limits::MAX_DEPTH)
            }
            ParseError::DepthLimit { limit, .. } => {
                write!(f, "expression exceeds nesting limit {limit}")
            }
            ParseError::Syntax { expected, .. } => write!(f, "expected {expected}"),
            ParseError::StringEscape { character, .. } => Advice::Escape(*character).fmt(f),
            ParseError::IriCharacter { character, .. } => Advice::IriCharacter(*character).fmt(f),
            ParseError::KeywordAsName { keyword, .. } => Advice::Keyword(keyword).fmt(f),
            ParseError::Unsupported { .. } => f.write_str("unsupported Manchester construct"),
            ParseError::Unresolved { name, role, .. } => {
                write!(f, "unresolved {role:?} name {name}")
            }
            ParseError::AmbiguousProperty { property, .. } => write!(
                f,
                "both object and data property roles confirmed for {property}"
            ),
            ParseError::UnresolvedProperty { property, .. } => {
                write!(f, "unresolved object or data property {property}")
            }
            ParseError::ResolutionMismatch { .. } => f.write_str("resolver changed a fixed IRI"),
            ParseError::ExpandedLimit { limit, .. } => write!(
                f,
                "expression exceeds {limit} bytes once names are resolved"
            ),
            ParseError::Structure(error) => error.fmt(f),
        }
    }
}

/// The text contains that of the error below it, so `source` goes on with the
/// source of that error: a printed chain has each reason once.
impl std::error::Error for ParseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Structure(error) => error.source(),
            _ => None,
        }
    }
}
