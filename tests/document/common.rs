use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_manchester_codec::DocumentLimits;

pub(crate) fn iri(text: &str) -> Iri<String> {
    Iri::parse_owned(text.to_owned()).unwrap()
}

pub(crate) fn limits(token_bytes: usize, prefixes: usize) -> DocumentLimits {
    DocumentLimits {
        token_bytes: NonZeroUsize::new(token_bytes).unwrap(),
        prefixes,
    }
}

pub(crate) fn class_limits(bytes: usize, depth: usize) -> owl_manchester_codec::Limits {
    owl_manchester_codec::Limits {
        input_bytes: NonZeroUsize::new(bytes).unwrap(),
        iri_bytes: NonZeroUsize::new(128).unwrap(),
        depth,
    }
}

pub(crate) fn property_role(property: &Iri<String>, role: owl_manchester_codec::NameRole) -> bool {
    use owl_manchester_codec::NameRole::*;
    matches!(
        (property.as_str(), role),
        ("urn:ex:knows", ObjectProperty) | ("urn:ex:age", DataProperty)
    )
}
