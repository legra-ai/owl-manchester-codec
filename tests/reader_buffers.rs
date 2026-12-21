//! A reader in reused buffers reads exactly as a fresh one does.

mod support;

use std::num::NonZeroUsize;

use owl_manchester_codec::{DocumentEvent, ManchesterReader, MemoryBudget, ReaderBuffers};
use support::{DataProperties, document_limits, drain, iri};

const DATA: DataProperties = DataProperties(&["d", "hasAge", "hasSSN", "age"]);

/// A reader without class expressions or a blank node scope.
fn plain(document: &str, buffers: ReaderBuffers) -> ManchesterReader<&[u8]> {
    ManchesterReader::with_buffers(document.as_bytes(), document_limits(), buffers)
}

fn reader(document: &str, buffers: ReaderBuffers) -> ManchesterReader<&[u8]> {
    DATA.configure(plain(document, buffers))
}

async fn fresh(document: &str) -> (Vec<DocumentEvent>, String) {
    let (events, end, _) = drain(reader(document, ReaderBuffers::new())).await;
    (events, end)
}

/// Reads `first` and then `second` in the same buffers; `second` must read
/// as it does in a fresh reader. Returns what both made of it.
async fn second_reads_as_fresh(first: &str, second: &str) -> (Vec<DocumentEvent>, String) {
    let (_, _, buffers) = drain(reader(first, ReaderBuffers::new())).await;
    let (events, end, _) = drain(reader(second, buffers)).await;
    let seen = (events, end);
    assert_eq!(seen, fresh(second).await);
    seen
}

const BODY: &str = "Ontology: <urn:o> Class: x:A SubClassOf: x:B";

#[tokio::test]
async fn prefixes_do_not_leak() {
    let first = format!("Prefix: x: <urn:one:> {BODY}");
    let second = format!("Prefix: x: <urn:two:> {BODY}");
    let (events, end) = second_reads_as_fresh(&first, &second).await;
    assert_eq!(end, "Ok(None)");
    assert!(!format!("{events:?}").contains("urn:one:"));
    // A prefix only the first document declared is unknown in the second.
    let (_, end) = second_reads_as_fresh(&first, BODY).await;
    assert!(end.contains("Err"), "{end}");
    // The same declarations again are no duplicates, standard ones included.
    let both = format!("Prefix: owl: <http://www.w3.org/2002/07/owl#> {first}");
    let (_, end) = second_reads_as_fresh(&both, &both).await;
    assert_eq!(end, "Ok(None)");
}

#[tokio::test]
async fn settings_do_not_leak() {
    // The scope and the property resolver.
    let anonymous = "Ontology: Individual: _:b Types: <urn:c>";
    let complex = "Ontology: Class: <urn:a> SubClassOf: <urn:p> some <urn:b>";
    for document in [anonymous, complex] {
        let (_, end, buffers) = drain(reader(document, ReaderBuffers::new())).await;
        assert_eq!(end, "Ok(None)");
        let (events, end, _) = drain(plain(document, buffers)).await;
        let (expected, expected_end, _) = drain(plain(document, ReaderBuffers::new())).await;
        assert_eq!((&events, &end), (&expected, &expected_end));
        assert!(end.contains("Err"), "{end}");
    }
    let list = "Ontology: Individual: <urn:a> DifferentFrom: <urn:b>, <urn:c> \
                DifferentIndividuals: <urn:a>, <urn:b>, <urn:c>";
    let two = NonZeroUsize::new(2).unwrap();
    let limited = reader(list, ReaderBuffers::new()).with_axiom_operand_limit(two);
    let (_, end, buffers) = drain(limited).await;
    assert!(end.contains("Limit"), "{end}");
    assert_eq!(drain(reader(list, buffers)).await.1, "Ok(None)");
}

#[tokio::test]
async fn a_document_that_stopped_anywhere_leaves_nothing_behind() {
    let first = "Prefix: x: <urn:one:>\nOntology: <urn:first> <urn:first:1>\nImport: <urn:i>\n\
        Annotations: rdfs:label \"a\\\"b\"@nl # a comment\n\
        Class: x:A\n SubClassOf: Annotations: x:n \"v\"^^x:t x:p some (x:B or not {_:b, x:i}),\n  \
        x:d some xsd:integer[>= 1, < \"9\"^^xsd:integer]\n HasKey: x:p x:d\n\
        Individual: _:b Types: x:A Facts: x:p x:i, not x:d 4.5\n";
    let second = "Prefix: x: <urn:two:> Ontology: <urn:second> Class: x:A \
        SubClassOf: x:p min 2 (x:B and x:C), x:D Individual: _:b Types: x:A";
    let expected = fresh(second).await;
    assert_eq!(expected.1, "Ok(None)");
    assert_eq!(fresh(first).await.1, "Ok(None)");
    for length in 0..=first.len() {
        // Cut off inside every construct, and abandoned after some events.
        let cut = &first[..length];
        let (_, _, mut buffers) = drain(reader(cut, ReaderBuffers::new())).await;
        for pulls in 0..5 {
            let (events, end, used) = drain(reader(second, buffers)).await;
            assert_eq!((events, end), expected, "after {length}, {pulls} pulls");
            let mut abandoned = reader(cut, used)
                .with_memory_budget(MemoryBudget::new(512))
                .unwrap();
            for _ in 0..pulls {
                let _ = abandoned.next_event().await;
            }
            buffers = abandoned.into_buffers();
        }
    }
}

#[tokio::test]
async fn buffers_move_between_budgets() {
    let body: String = (0..2000)
        .map(|index| format!("Class: x:A{index} SubClassOf: x:B\n"))
        .collect();
    let document = format!("Prefix: x: <urn:e:> Ontology: <urn:o>\n{body}");
    let expected = fresh(&document).await;
    let mut buffers = ReaderBuffers::new();
    for bytes in [1 << 20, 512, 4096, 1 << 16, 8192] {
        let reader = reader(&document, buffers)
            .with_memory_budget(MemoryBudget::new(bytes))
            .unwrap();
        let (events, end, used) = drain(reader).await;
        assert_eq!((events, end), expected, "{bytes}");
        buffers = used;
    }
}

#[tokio::test]
async fn one_set_of_buffers_reads_the_w3c_examples_as_fresh_readers_do() {
    let mut buffers = ReaderBuffers::new();
    for text in [
        include_str!("w3c/primer-section-13.omn"),
        include_str!("w3c/manchester-section-3.omn"),
    ] {
        // Every line end is a place where a document may break off.
        for (end, _) in text.match_indices('\n') {
            for document in [&text[..=end], text] {
                let (events, outcome, used) = drain(reader(document, buffers)).await;
                assert_eq!((events, outcome), fresh(document).await, "{end}");
                buffers = used;
            }
        }
    }
}

#[tokio::test]
async fn the_blank_node_scope_does_not_leak() {
    let document = "Ontology: Individual: _:b Types: <urn:c>";
    let mut seen = Vec::new();
    let mut buffers = ReaderBuffers::new();
    for scope in ["urn:one", "urn:two"] {
        let reader = plain(document, buffers).with_blank_scope(iri(scope));
        let (events, _, used) = drain(reader).await;
        let new = plain(document, ReaderBuffers::new()).with_blank_scope(iri(scope));
        assert_eq!(events, drain(new).await.0);
        seen.push(events);
        buffers = used;
    }
    assert_ne!(seen[0], seen[1]);
}
