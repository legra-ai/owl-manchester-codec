//! Manchester prefix declarations and abbreviated IRIs, built on
//! [`iri_namespace`].

use iri_namespace::{
    ExpansionError, LocalGrammar, NameSyntax, PrefixLabel, PrefixMap, RedeclarationPolicy,
};
use iri_rfc3987::Iri;

use crate::{frame_keyword, reserved};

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

    pub(crate) fn of(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|prefix| prefix.label() == label)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Rdf => "rdf",
            Self::Rdfs => "rdfs",
            Self::Owl => "owl",
            Self::Xsd => "xsd",
        }
    }

    pub(crate) fn namespace(self) -> &'static str {
        match self {
            Self::Rdf => "http://www.w3.org/1999/02/22-rdf-syntax-ns#",
            Self::Rdfs => "http://www.w3.org/2000/01/rdf-schema#",
            Self::Owl => "http://www.w3.org/2002/07/owl#",
            Self::Xsd => "http://www.w3.org/2001/XMLSchema#",
        }
    }

    /// Whether `namespace` may be declared for `label`: a standard label
    /// keeps its fixed namespace.
    fn admits(label: &str, namespace: &Iri<String>) -> bool {
        Self::of(label).is_none_or(|fixed| fixed.namespace() == namespace.as_str())
    }

    /// The full IRI text of `prefix:local` for a lexically valid local name.
    pub(crate) fn expand(self, local: &str) -> String {
        let namespace = self.namespace();
        let mut text = String::with_capacity(namespace.len() + local.len());
        text.push_str(namespace);
        text.push_str(local);
        text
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
    pub(crate) fn parse(word: &'a str) -> Option<Self> {
        let (prefix, local) = word.split_once(':').unwrap_or(("", word));
        if !prefix.is_empty() && !Self::usable_label(prefix) {
            return None;
        }
        LOCAL_GRAMMAR.validate(local).ok()?;
        Some(Self { prefix, local })
    }

    /// Whether a non-empty label can be declared and read back.
    fn usable_label(label: &str) -> bool {
        !reserved(label)
            && !frame_keyword(label)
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
}

impl DocumentPrefixes {
    pub(crate) fn new() -> Self {
        Self {
            map: PrefixMap::new(RedeclarationPolicy::Reject),
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }

    /// Validate a declaration without recording it.
    pub(crate) fn check(&self, name: &str, namespace: &Iri<String>) -> Result<(), PrefixRejection> {
        if !(name.is_empty() || AbbreviatedIri::usable_label(name))
            || !StandardPrefix::admits(name, namespace)
        {
            return Err(PrefixRejection::Invalid);
        }
        if self.map.get(name).is_some() {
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
        self.map
            .declare(label, namespace)
            .map(|_| ())
            .map_err(|_| PrefixRejection::Duplicate)
    }

    /// Bind every standard prefix the document did not declare. Called once
    /// the prefix section has ended, so later lookups need only this map.
    pub(crate) fn bind_standard(&mut self) {
        for prefix in StandardPrefix::ALL {
            if self.map.get(prefix.label()).is_none() {
                let label = PrefixLabel::try_new(prefix.label().to_owned())
                    .expect("standard prefix labels are PN_PREFIX");
                let namespace = Iri::parse_owned(prefix.namespace().to_owned())
                    .expect("standard namespaces are absolute IRIs");
                self.map
                    .declare(label, namespace)
                    .expect("an undeclared label binds");
            }
        }
    }

    pub(crate) fn expand(&self, name: AbbreviatedIri<'_>) -> Result<Iri<String>, ExpansionError> {
        self.map.expand(name.prefix, name.local, SYNTAX)
    }

    /// Write `iri` as a prefixed name when a declared namespace allows it,
    /// and as `<full IRI>` otherwise.
    pub(crate) fn write_iri(&self, iri: &Iri<String>, out: &mut String) {
        self.map
            .abbreviate(iri, SYNTAX)
            .write_to(SYNTAX, out)
            .expect("writing to a String cannot fail");
    }
}
