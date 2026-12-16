use iri_rfc3987::Iri;

/// A lexically valid name in the input.
#[derive(Debug)]
pub enum Name<'a> {
    /// An absolute IRI written explicitly or expanded from a fixed prefix.
    Full(Iri<&'a str>),
    /// An abbreviated or bare name. Bare names use the caller's default prefix.
    Short(&'a str),
}

/// The OWL entity kind required at the use site.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NameRole {
    Class,
    ObjectProperty,
    DataProperty,
    NamedIndividual,
    Datatype,
}
