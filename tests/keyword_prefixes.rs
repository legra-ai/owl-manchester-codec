//! Prefixes that are spelled like a keyword.
//!
//! A prefix name ends in a colon, and must not be a keyword. So `Class:` is
//! none, and `some:` is one, because the keyword `some` has no colon.

mod support;

use std::num::NonZeroUsize;

use owl_manchester_codec::{
    DocumentEvent, DocumentLimits, Limits, ManchesterReader, ReadError, ReadFailure, WriteError,
};
use owl_structural_model::OntologyId;
use support::{DataProperties, iri, writer};

/// Every keyword of the grammar that ends in a colon, without it.
const WITH_COLON: [&str; 31] = [
    "Prefix",
    "Ontology",
    "Import",
    "Annotations",
    "Datatype",
    "Class",
    "ObjectProperty",
    "DataProperty",
    "AnnotationProperty",
    "Individual",
    "EquivalentTo",
    "SubClassOf",
    "DisjointWith",
    "DisjointUnionOf",
    "HasKey",
    "Domain",
    "Range",
    "Characteristics",
    "SubPropertyOf",
    "InverseOf",
    "SubPropertyChain",
    "Types",
    "Facts",
    "SameAs",
    "DifferentFrom",
    "EquivalentClasses",
    "DisjointClasses",
    "EquivalentProperties",
    "DisjointProperties",
    "SameIndividual",
    "DifferentIndividuals",
];

/// Every other keyword of the grammar that is a word, except those that are
/// also in [`WITH_COLON`], such as `Class`.
const WITHOUT_COLON: [&str; 30] = [
    "NamedIndividual",
    "integer",
    "decimal",
    "float",
    "string",
    "inverse",
    "or",
    "and",
    "not",
    "length",
    "minLength",
    "maxLength",
    "pattern",
    "langRange",
    "that",
    "some",
    "only",
    "value",
    "Self",
    "min",
    "max",
    "exactly",
    "Functional",
    "InverseFunctional",
    "Reflexive",
    "Irreflexive",
    "Symmetric",
    "Asymmetric",
    "Transitive",
    "o",
];

const DATA: DataProperties = DataProperties(&["d"]);

/// Names with the prefix `p` wherever a document can have one, next to the
/// keywords themselves. Some local names are keywords too.
const DOCUMENT: &str = r#"Prefix: p: <http://example.org/iri#>
Ontology: p:ontology p:version
Import: p:import
Annotations: p:n p:i, p:n "text"^^p:t

AnnotationProperty: p:n
    Range: p:t
Datatype: p:t
    EquivalentTo: integer[>= 1] or not p:u or p:u[minLength 1] and {"a"^^p:t}
ObjectProperty: p:r
    Characteristics: Functional, Transitive
    Domain: p:Person
    InverseOf: inverse p:q
    SubPropertyChain: p:r o p:o o inverse p:q
DataProperty: p:d
    Characteristics: Functional
    Range: p:t, integer
Class: p:Person
    SubClassOf: p:r some p:some, p:Person that p:r some p:B and not p:q only p:B,
        inverse p:r only (p:Person and not p:B), p:r value p:i, p:r Self,
        p:r min 2 p:B, p:r max 3, p:r exactly 1 p:Class, {p:i , p:value},
        p:d some p:t, p:d only not p:t, p:d value "x"^^p:t, p:d max 1 integer
    HasKey: p:r p:d
Individual: p:i
    Annotations: p:n p:i
    Types: p:Person, not p:B
    Facts: p:r p:value, not p:q p:i, p:d "x"^^p:t, not p:d 5
    SameAs: p:value
DisjointClasses: p:Person, p:B
EquivalentProperties: p:r, inverse p:q
DifferentIndividuals: p:i, p:k
"#;

fn with_prefix(prefix: &str) -> String {
    DOCUMENT
        .replace(" p:", &format!(" {prefix}:"))
        .replace("(p:", &format!("({prefix}:"))
        .replace("{p:", &format!("{{{prefix}:"))
        .replace("^^p:", &format!("^^{prefix}:"))
}

fn declaration(name: &str) -> DocumentEvent {
    DocumentEvent::Prefix {
        name: name.to_owned(),
        namespace: iri("http://example.org/iri#"),
    }
}

const fn size() -> NonZeroUsize {
    NonZeroUsize::new(1 << 16).unwrap()
}

const fn document_limits() -> DocumentLimits {
    DocumentLimits {
        token_bytes: size(),
        prefixes: 8,
    }
}

#[tokio::test]
async fn a_keyword_with_its_colon_is_no_prefix() {
    for name in WITH_COLON {
        let document = format!("Prefix: {name}: <http://example.org/iri#> Ontology:");
        let mut reader = ManchesterReader::new(document.as_bytes(), document_limits());
        assert!(
            matches!(
                reader.next_event().await,
                Err(ReadFailure {
                    error: ReadError::PrefixDeclaration { offset: 8 },
                    ..
                })
            ),
            "{name}"
        );
        assert!(
            matches!(
                writer().write_event(&declaration(name)).await,
                Err(WriteError::PrefixDeclaration { .. })
            ),
            "{name}"
        );
    }
}

#[tokio::test]
async fn a_keyword_without_a_colon_can_be_a_prefix() {
    let expected = DATA.read(DOCUMENT).await;
    for name in WITHOUT_COLON {
        let events = DATA.read(&with_prefix(name)).await;
        assert_eq!(events[0], declaration(name));
        assert_eq!(events[1..], expected[1..], "{name}");
    }
}

#[tokio::test]
async fn the_writer_uses_such_a_prefix() {
    for name in WITHOUT_COLON {
        let (_, written) = DATA.round_trip(&with_prefix(name)).await;
        for part in [
            format!("Prefix: {name}: <http://example.org/iri#>\n"),
            format!("\nClass: {name}:Person\n"),
            format!("{name}:r some {name}:some"),
            format!("inverse {name}:q"),
            format!("\"x\"^^{name}:t"),
        ] {
            assert!(written.contains(&part), "{part}: {written}");
        }
        assert_eq!(
            written.matches("<http://example.org/iri#").count(),
            7,
            "{written}"
        );
    }
}

/// The first pass gives the same properties, and with them the second pass
/// the same events.
#[tokio::test]
async fn the_first_pass_reads_such_a_prefix() {
    let expected = in_two_passes(DOCUMENT).await;
    for name in WITHOUT_COLON {
        let events = in_two_passes(&with_prefix(name)).await;
        assert_eq!(events[1..], expected[1..], "{name}");
    }
}

async fn in_two_passes(document: &str) -> Vec<DocumentEvent> {
    let mut first = ManchesterReader::new(document.as_bytes(), document_limits());
    let mut declared = first.declared_properties(size()).await.unwrap();
    // Used in the document, but without a frame of its own.
    for undeclared in ["q", "o"] {
        declared.declare(&owl_structural_model::Entity::object_property(iri(
            &format!("http://example.org/iri#{undeclared}"),
        )));
    }
    let limits = Limits {
        input_bytes: size(),
        iri_bytes: size(),
        depth: 32,
    };
    let mut reader = ManchesterReader::new(document.as_bytes(), document_limits())
        .with_declared_properties(limits, None, declared);
    let mut events = Vec::new();
    while let Some(event) = reader.next_event().await.unwrap() {
        events.push(event);
    }
    assert_eq!(
        events[1],
        DocumentEvent::Ontology(OntologyId::versioned(
            iri("http://example.org/iri#ontology"),
            iri("http://example.org/iri#version"),
        ))
    );
    events
}
