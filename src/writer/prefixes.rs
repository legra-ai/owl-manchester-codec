//! The writer's prefixes and the names it writes with them.

use iri_namespace::{
    Abbreviator, IriForm, IriPlace, PrefixBinding, PrefixLabel, PrefixMap, PrefixedName,
    RedeclarationPolicy,
};
use iri_rfc3987::Iri;

use crate::document::keyword::UnreadConstruct;
use crate::prefixes::{DocumentPrefixes, PrefixRejection, SYNTAX};

/// The prefixes that the document being written declares.
pub(crate) struct WriterPrefixes {
    names: Abbreviator,
}

impl WriterPrefixes {
    pub(super) fn new() -> Self {
        let map = PrefixMap::new(RedeclarationPolicy::Reject);
        Self {
            names: Abbreviator::new(map, SYNTAX),
        }
    }

    /// Validate a declaration without recording it.
    pub(super) fn check(&self, name: &str, namespace: &Iri<String>) -> Result<(), PrefixRejection> {
        DocumentPrefixes::check_in(self.names.prefixes(), name, namespace)
    }

    /// Record one declaration.
    pub(super) fn declare(
        &mut self,
        name: &str,
        namespace: Iri<String>,
    ) -> Result<(), PrefixRejection> {
        self.check(name, &namespace)?;
        let label = PrefixLabel::try_new(name.to_owned()).map_err(|_| PrefixRejection::Invalid)?;
        self.names
            .declare_binding(PrefixBinding::new(label, namespace))
            .map(|_| ())
            .map_err(|_| PrefixRejection::Duplicate)
    }

    /// The prefixed name of `iri`, or `None` when it is written in full.
    #[inline]
    pub(crate) fn name<'a>(&'a mut self, iri: &'a Iri<String>) -> Option<PrefixedName<'a>> {
        if self.names.prefixes().is_empty() {
            return None;
        }
        match self.names.abbreviate(iri.as_str(), IriPlace::Object) {
            // `Rule:` would be read as the start of a rule.
            IriForm::Prefixed(name)
                if name.len() == name.head().len()
                    && UnreadConstruct::of(name.prefix()).is_some() =>
            {
                None
            }
            IriForm::Prefixed(name) => Some(name),
            _ => None,
        }
    }
}
