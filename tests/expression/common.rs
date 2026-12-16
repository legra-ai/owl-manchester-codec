use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_manchester_codec::{Limits, Name, NameRole};

pub(crate) fn iri(value: &str) -> Iri<String> {
    Iri::parse_owned(value.to_owned()).unwrap()
}

pub(crate) fn options(depth: usize) -> Limits {
    Limits {
        input_bytes: NonZeroUsize::new(512).unwrap(),
        iri_bytes: NonZeroUsize::new(128).unwrap(),
        depth,
    }
}

pub(crate) fn resolve(name: Name<'_>, role: NameRole) -> Option<Iri<String>> {
    match (name, role) {
        (Name::Full(iri), _) => Some(iri.into()),
        (Name::Short("hasChild" | "ex:hasChild"), NameRole::ObjectProperty) => {
            Some(iri("urn:test:hasChild"))
        }
        (Name::Short(name @ ("Person" | "Doctor" | "Nurse" | "Ärztin")), NameRole::Class) => {
            Some(iri(&format!("urn:test:{name}")))
        }
        _ => None,
    }
}
