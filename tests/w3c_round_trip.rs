//! Pinned W3C Manchester examples survive a reader, writer, reader round trip.

mod support;

use owl_manchester_codec::DocumentEvent;
use owl_structural_model::OntologyId;
use support::{DataProperties, OneByteAtATime, iri, kinds};

const PRIMER: &str = include_str!("w3c/primer-section-13.omn");
const SPECIFICATION: &str = include_str!("w3c/manchester-section-3.omn");

const PRIMER_DATA: DataProperties = DataProperties(&["hasAge", "hasSSN", "age"]);
const SPECIFICATION_DATA: DataProperties = DataProperties(&[
    "hasAge",
    "hasVerifiedAge",
    "hasAgeInYears",
    "hasSSN",
    "hasFirstName",
    "favoriteNumber",
    "favouriteNumber",
    "favouriteInteger",
    "favoriteInteger",
    "favouriteReal",
]);

/// The specification abbreviates repeated list items and annotations with
/// `...`. Remove exactly those elisions, as recorded in `w3c/SOURCE.md`.
const ELISIONS: [(&str, usize); 6] = [
    ("    Annotations: ...\n", 7),
    ("Annotations: ... ", 10),
    (" ,...", 18),
    (",...", 1),
    (", ...", 1),
    (" o...", 1),
];

fn specification() -> String {
    let mut text = SPECIFICATION.to_owned();
    for (elision, count) in ELISIONS {
        assert_eq!(text.matches(elision).count(), count, "{elision:?}");
        text = text.replace(elision, "");
    }
    assert!(!text.contains("..."));
    text
}

#[tokio::test]
async fn primer_sample_ontology_round_trips() {
    let (events, written) = PRIMER_DATA.round_trip(PRIMER).await;
    assert_eq!(events.len(), 131);
    assert_eq!(
        events[4],
        DocumentEvent::Ontology(OntologyId::named(iri("http://example.com/owl/families")))
    );
    assert_eq!(
        events[5],
        DocumentEvent::Import(iri("http://example.org/otherOntologies/families.owl"))
    );
    assert!(written.contains("\nClass: :Person\n"));
    assert_eq!(kinds(&events).len(), 31);
}

#[tokio::test]
async fn specification_quick_reference_round_trips() {
    let (events, written) = SPECIFICATION_DATA.round_trip(&specification()).await;
    assert_eq!(events.len(), 69);
    assert_eq!(
        events[2],
        DocumentEvent::Ontology(OntologyId::versioned(
            iri("http://example.com/owl/families"),
            iri("http://example.com/owl/families-v1"),
        ))
    );
    assert!(written.contains("\nIndividual: _:child1\n"));
    assert_eq!(kinds(&events).len(), 34);
}

#[tokio::test]
async fn tokens_split_across_reads_lex_the_same() {
    let whole = PRIMER_DATA.read(PRIMER).await;
    let split = PRIMER_DATA
        .read_from(OneByteAtATime(PRIMER.as_bytes()))
        .await;
    assert_eq!(split, whole);
    let specification = specification();
    let whole = SPECIFICATION_DATA.read(&specification).await;
    let split = SPECIFICATION_DATA
        .read_from(OneByteAtATime(specification.as_bytes()))
        .await;
    assert_eq!(split, whole);
}
