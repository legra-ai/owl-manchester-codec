//! [`ReportedName`]: the name that an error is about.

use std::fmt;

use iri_rfc3987::Iri;

/// The name that an error is about.
///
/// Its text is `<http://example.org/weight>` or `ex:weight`. Of a name with more
/// than 160 characters it has the first 100 and the last 60, with `…` between
/// them. The value itself has the whole name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReportedName {
    /// The full IRI.
    Iri(Iri<String>),
    /// The name as it is in the text: its prefix is not declared, or the caller
    /// resolves names and gave no IRI for it.
    Written(String),
}

impl ReportedName {
    /// The characters that a message has of the start of a long name.
    const HEAD: usize = 100;
    /// The characters that a message has of its end.
    const TAIL: usize = 60;

    /// The full IRI, if it is known.
    #[must_use]
    pub const fn iri(&self) -> Option<&Iri<String>> {
        match self {
            Self::Iri(iri) => Some(iri),
            Self::Written(_) => None,
        }
    }

    /// Replace a name as written by the IRI that `expand` gives for it.
    pub(crate) fn expand(&mut self, expand: impl FnOnce(&str) -> Option<Iri<String>>) {
        if let Self::Written(name) = self
            && let Some(iri) = expand(name)
        {
            *self = Self::Iri(iri);
        }
    }

    /// `iri` as the text of an error has it.
    pub(crate) fn shown(iri: &Iri<String>) -> impl fmt::Display {
        fmt::from_fn(move |f| {
            f.write_str("<")?;
            Self::limited(iri.as_str(), f)?;
            f.write_str(">")
        })
    }

    /// Write `name`, or its start and end if it is long.
    fn limited(name: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let boundary = |at: Option<(usize, char)>| at.map_or(0, |(at, _)| at);
        // Looks at no more characters than it writes.
        if name.char_indices().nth(Self::HEAD + Self::TAIL).is_none() {
            return f.write_str(name);
        }
        let head = boundary(name.char_indices().nth(Self::HEAD));
        let tail = boundary(name.char_indices().nth_back(Self::TAIL - 1));
        write!(f, "{}…{}", &name[..head], &name[tail..])
    }
}

impl fmt::Display for ReportedName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Iri(iri) => Self::shown(iri).fmt(f),
            Self::Written(name) => Self::limited(name, f),
        }
    }
}
