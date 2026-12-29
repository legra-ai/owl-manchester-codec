//! Manchester prefix declarations and abbreviated IRIs, built on
//! [`iri_namespace`].

use std::collections::HashMap;

use iri_namespace::{
    ExpansionError, LocalGrammar, NameSyntax, PrefixLabel, PrefixMap, RedeclarationPolicy,
};
use iri_rfc3987::Iri;

use crate::frame_keyword;

/// The name syntax of every prefixed name in this crate.
pub(crate) const SYNTAX: NameSyntax = NameSyntax::OwlManchester;

/// The local-name grammar of [`SYNTAX`] (SPARQL 1.0 `PN_LOCAL`).
pub(crate) const LOCAL_GRAMMAR: LocalGrammar = LocalGrammar::PnLocalSparql10;

/// A prefix with a fixed namespace that every Manchester document may use
/// without declaring it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StandardPrefix {
    Rdf,
    Rdfs,
    Owl,
    Xsd,
}

impl StandardPrefix {
    const ALL: [Self; 4] = [Self::Rdf, Self::Rdfs, Self::Owl, Self::Xsd];

    /// What the four namespaces have in common.
    const START: &str = "http://www.w3.org/";

    pub(crate) fn of(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|prefix| prefix.label() == label)
    }

    /// The prefix whose namespace `iri` starts with, and the rest of `iri`.
    pub(crate) fn split(iri: &str) -> Option<(Self, &str)> {
        // Most names are not of W3C, and most that are belong to a datatype.
        let rest = iri.strip_prefix(Self::START)?;
        [Self::Xsd, Self::Owl, Self::Rdfs, Self::Rdf]
            .into_iter()
            .find_map(|prefix| Some((prefix, rest.strip_prefix(prefix.path())?)))
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Rdf => "rdf",
            Self::Rdfs => "rdfs",
            Self::Owl => "owl",
            Self::Xsd => "xsd",
        }
    }

    pub(crate) const fn namespace(self) -> &'static str {
        match self {
            Self::Rdf => "http://www.w3.org/1999/02/22-rdf-syntax-ns#",
            Self::Rdfs => "http://www.w3.org/2000/01/rdf-schema#",
            Self::Owl => "http://www.w3.org/2002/07/owl#",
            Self::Xsd => "http://www.w3.org/2001/XMLSchema#",
        }
    }

    /// The namespace without [`Self::START`].
    const fn path(self) -> &'static str {
        self.namespace().split_at(Self::START.len()).1
    }

    /// Whether `namespace` may be declared for `label`: a standard label
    /// keeps its fixed namespace.
    fn admits(label: &str, namespace: &Iri<String>) -> bool {
        Self::of(label).is_none_or(|fixed| fixed.namespace() == namespace.as_str())
    }

    /// The label with its parsed namespace.
    fn binding(self) -> (String, Iri<String>) {
        let namespace = Iri::parse_owned(self.namespace().to_owned())
            .expect("standard namespaces are absolute IRIs");
        (self.label().to_owned(), namespace)
    }

    /// The IRI of `prefix:local` for a local name the lexer validated.
    pub(crate) fn iri(self, local: &str) -> Iri<String> {
        Iri::parse(self.namespace())
            .expect("standard namespaces are absolute IRIs")
            .with_suffix(local)
            .expect("a SPARQL 1.0 local name extends a standard namespace")
    }
}

/// A lexically valid Manchester `abbreviatedIRI` or simple IRI.
///
/// A simple IRI has no colon and uses the default (empty) prefix.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AbbreviatedIri<'a> {
    prefix: &'a str,
    local: &'a str,
}

impl<'a> AbbreviatedIri<'a> {
    /// A prefixed name the lexer read, split at `colon`: both parts are
    /// lexically valid, so only the label is compared with the keywords.
    pub(crate) fn lexed(text: &'a str, colon: usize) -> Option<Self> {
        let (prefix, local) = (&text[..colon], &text[colon + 1..]);
        if frame_keyword(prefix) {
            return None;
        }
        Some(Self { prefix, local })
    }

    /// A name the lexer read: a bare simple IRI or `prefix:local`.
    pub(crate) fn of_lexed(text: &'a str) -> Option<Self> {
        match text.find(':') {
            Some(colon) => Self::lexed(text, colon),
            None => Some(Self {
                prefix: "",
                local: text,
            }),
        }
    }

    /// Whether a non-empty label can be declared and read back.
    ///
    /// A prefix name has its colon with it, so only the keywords that end in
    /// one are excluded: `Class:` is a keyword, `some:` is not.
    fn usable_label(label: &str) -> bool {
        !frame_keyword(label)
            && PrefixLabel::try_new(label).is_ok_and(|label| SYNTAX.accepts_prefix(&label))
    }

    pub(crate) fn local(self) -> &'a str {
        self.local
    }

    /// The standard prefix this name uses, if any.
    pub(crate) fn standard(self) -> Option<StandardPrefix> {
        StandardPrefix::of(self.prefix)
    }
}

/// Why a prefix declaration was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PrefixRejection {
    /// The label is not a usable Manchester prefix name, or a standard
    /// label is bound to another namespace.
    Invalid,
    /// The label is already declared in this document.
    Duplicate,
}

/// The prefix declarations of one Manchester document.
#[derive(Debug)]
pub(crate) struct DocumentPrefixes {
    map: PrefixMap,
    /// The bindings of `map`, then the standard ones, with parsed
    /// namespaces that expansion extends without parsing them again. Bounded
    /// by the prefix limit plus the standard prefixes.
    namespaces: Vec<(String, Iri<String>)>,
    /// Indices into `namespaces` by label, when there are more than
    /// [`Self::MAX_SCANNED`]. Bounded as `namespaces` is.
    by_label: HashMap<String, usize>,
    /// Standard bindings of an earlier document, not in use yet. At most
    /// four.
    standard: Vec<(String, Iri<String>)>,
}

impl DocumentPrefixes {
    /// The most bindings that room is kept for between documents.
    const MAX_KEPT: usize = 16;

    /// The most bindings searched one after another for a label.
    const MAX_SCANNED: usize = 32;

    pub(crate) fn new() -> Self {
        Self {
            map: PrefixMap::new(RedeclarationPolicy::Reject),
            namespaces: Vec::new(),
            by_label: HashMap::new(),
            standard: Vec::new(),
        }
    }

    /// An empty table that keeps the allocations of this one's standard
    /// bindings, whose namespaces are the same in every document.
    pub(crate) fn into_empty(self) -> Self {
        let Self {
            mut namespaces,
            mut standard,
            ..
        } = self;
        for binding in namespaces.drain(..) {
            let label = binding.0.as_str();
            // One declared by the document is there twice.
            if StandardPrefix::of(label).is_some() && standard.iter().all(|kept| kept.0 != label) {
                standard.push(binding);
            }
        }
        namespaces.shrink_to(Self::MAX_KEPT);
        Self {
            map: PrefixMap::new(RedeclarationPolicy::Reject),
            namespaces,
            by_label: HashMap::new(),
            standard,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }

    pub(crate) fn is_declared(&self, name: &str) -> bool {
        self.map.get(name).is_some()
    }

    /// Validate a declaration without recording it.
    pub(crate) fn check(&self, name: &str, namespace: &Iri<String>) -> Result<(), PrefixRejection> {
        Self::check_in(&self.map, name, namespace)
    }

    /// Check that `name` may be declared for `namespace` in `map`.
    pub(crate) fn check_in(
        map: &PrefixMap,
        name: &str,
        namespace: &Iri<String>,
    ) -> Result<(), PrefixRejection> {
        if !(name.is_empty() || AbbreviatedIri::usable_label(name))
            || !StandardPrefix::admits(name, namespace)
        {
            return Err(PrefixRejection::Invalid);
        }
        if map.get(name).is_some() {
            return Err(PrefixRejection::Duplicate);
        }
        Ok(())
    }

    /// Record one declaration from the document's prefix section.
    pub(crate) fn declare(
        &mut self,
        name: &str,
        namespace: Iri<String>,
    ) -> Result<(), PrefixRejection> {
        self.check(name, &namespace)?;
        let label = PrefixLabel::try_new(name.to_owned()).map_err(|_| PrefixRejection::Invalid)?;
        self.namespaces.push((name.to_owned(), namespace.clone()));
        self.map
            .declare(label, namespace)
            .map(|_| ())
            .map_err(|_| PrefixRejection::Duplicate)
    }

    /// Bind every standard prefix the document did not declare. Called once
    /// the prefix section has ended, for [`Self::expand`] only.
    pub(crate) fn bind_standard(&mut self) {
        for prefix in StandardPrefix::ALL {
            let label = prefix.label();
            if self.map.get(label).is_none() {
                let kept = self.standard.iter().position(|(kept, _)| kept == label);
                let binding = match kept {
                    Some(index) => self.standard.swap_remove(index),
                    None => prefix.binding(),
                };
                self.namespaces.push(binding);
            }
        }
        if self.namespaces.len() > Self::MAX_SCANNED {
            let labels = self.namespaces.iter().enumerate();
            self.by_label = labels
                .map(|(index, (label, _))| (label.clone(), index))
                .collect();
        }
    }

    /// The namespace of `label`. Many bindings are hashed, so that a name
    /// costs no more in a document that declares thousands of prefixes.
    fn namespace(&self, label: &str) -> Option<&Iri<String>> {
        let binding = if self.by_label.is_empty() {
            self.namespaces.iter().find(|(known, _)| known == label)
        } else {
            self.namespaces.get(*self.by_label.get(label)?)
        };
        binding.map(|(_, namespace)| namespace)
    }

    /// Expand a name whose parts the lexer validated: the namespace's last
    /// component is read again with the local name, nothing else.
    pub(crate) fn expand(&self, name: AbbreviatedIri<'_>) -> Result<Iri<String>, ExpansionError> {
        let namespace =
            self.namespace(name.prefix)
                .ok_or_else(|| ExpansionError::UnknownPrefix {
                    prefix: name.prefix.to_owned(),
                })?;
        namespace
            .with_suffix(name.local)
            .map_err(|_| ExpansionError::InvalidIri {
                text: format!("{}{}", namespace.as_str(), name.local),
            })
    }
}
