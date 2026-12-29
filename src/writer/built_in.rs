//! [`BuiltInName`]: a name that OWL 2 itself defines.

use iri_rfc3987::Iri;
use owl_structural_model::{
    BuiltInEntity, OwlDatatype, ReservedAnnotationProperty, VocabularyTerm,
};

use crate::prefixes::StandardPrefix;

/// A name that OWL 2 itself defines, such as `owl:Thing`, `rdfs:label` or
/// `xsd:integer`.
///
/// It always has its standard prefix, which the grammar pre-defines. The OWL
/// API knows `owl:Thing` and `rdfs:label` in this spelling only.
#[derive(Clone, Copy)]
pub(crate) struct BuiltInName<'a> {
    prefix: StandardPrefix,
    local: &'a str,
}

impl<'a> BuiltInName<'a> {
    pub(crate) fn of(iri: &'a Iri<String>) -> Option<Self> {
        let (prefix, local) = StandardPrefix::split(iri.as_str())?;
        let is_built_in = BuiltInEntity::from_iri(iri).is_some()
            || ReservedAnnotationProperty::from_iri(iri).is_some()
            || OwlDatatype::from_iri(iri).is_some();
        is_built_in.then_some(Self { prefix, local })
    }

    /// The label of the prefix, the colon, and the local name.
    pub(crate) const fn parts(self) -> [&'a str; 3] {
        [self.prefix.label(), ":", self.local]
    }
}
