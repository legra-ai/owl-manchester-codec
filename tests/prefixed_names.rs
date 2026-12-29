//! Prefix shortening in the writer and prefixed-name expansion in the reader.

mod support;

use owl_manchester_codec::{DocumentEvent, WriteError};
use owl_structural_model::{
    AnnotationSubject, AnnotationValue, Axiom, ClassExpression, Entity, Individual, OntologyId,
    OwlLiteral,
};
use support::{DataProperties, Document, iri, write, writer};

const NO_DATA: DataProperties = DataProperties(&[]);

fn prefix(name: &str, namespace: &str) -> DocumentEvent {
    DocumentEvent::Prefix {
        name: name.to_owned(),
        namespace: iri(namespace),
    }
}

fn axiom(axiom: Axiom) -> DocumentEvent {
    DocumentEvent::Axiom(Box::new(axiom))
}

fn class(text: &str) -> ClassExpression {
    ClassExpression::named(iri(text))
}

fn events(body: Vec<Axiom>) -> Vec<DocumentEvent> {
    let mut events = vec![
        prefix("", "urn:ex#"),
        prefix("ex", "http://example.org/vocab/"),
        prefix("deep", "http://example.org/vocab/deep/"),
        prefix("xsd", "http://www.w3.org/2001/XMLSchema#"),
        DocumentEvent::Ontology(OntologyId::named(iri("http://example.org/vocab/onto"))),
    ];
    events.extend(body.into_iter().map(axiom));
    events.push(DocumentEvent::End);
    events
}

#[tokio::test]
async fn writes_declared_namespaces_as_prefixed_names_and_reads_them_back() {
    let typed = OwlLiteral::typed("7", iri("http://www.w3.org/2001/XMLSchema#integer")).unwrap();
    let events = events(vec![
        Axiom::declaration(Entity::class(iri("urn:ex#A"))),
        Axiom::annotation_assertion(
            iri("http://example.org/vocab/note"),
            AnnotationSubject::Iri(iri("urn:ex#A")),
            AnnotationValue::Literal(typed),
        ),
        Axiom::sub_class_of(class("urn:ex#A"), class("http://example.org/vocab/B")),
        Axiom::sub_class_of(class("urn:ex#A"), class("http://example.org/vocab/deep/C")),
        Axiom::declaration(Entity::named_individual(iri(
            "http://example.org/vocab/a-1.b",
        ))),
        Axiom::class_assertion(
            class("urn:ex#A"),
            Individual::named(iri("http://example.org/vocab/a-1.b")),
        ),
    ]);
    let written = write(&events).await;
    assert!(
        written.contains("Prefix: ex: <http://example.org/vocab/>\n"),
        "{written}"
    );
    assert!(written.contains("\nClass: :A\n"), "{written}");
    assert!(written.contains("SubClassOf: ex:B"), "{written}");
    // The longest declared namespace wins.
    assert!(written.contains("deep:C"), "{written}");
    assert!(written.contains("ex:a-1.b"), "{written}");
    assert!(written.contains("\"7\"^^xsd:integer"), "{written}");
    assert!(!written.contains("<urn:ex#A>"), "{written}");
    let reread = NO_DATA.read(&written).await;
    assert_eq!(Document::new(&reread), Document::new(&events), "{written}");
}

#[tokio::test]
async fn falls_back_to_full_iris_when_no_prefixed_name_reads_back() {
    let events = events(vec![
        // No declared namespace matches.
        Axiom::declaration(Entity::class(iri("urn:other#A"))),
        // A namespace matches, but the local part is empty, contains a
        // colon or slash, or ends with a dot: not SPARQL 1.0 PN_LOCAL.
        Axiom::declaration(Entity::class(iri("http://example.org/vocab/"))),
        Axiom::declaration(Entity::class(iri("http://example.org/vocab/a:b"))),
        Axiom::declaration(Entity::class(iri("http://example.org/vocab/x/y"))),
        Axiom::declaration(Entity::class(iri("http://example.org/vocab/end."))),
        Axiom::declaration(Entity::class(iri("urn:ex#with%20escape"))),
    ]);
    let written = write(&events).await;
    for full in [
        "<urn:other#A>",
        "<http://example.org/vocab/>",
        "<http://example.org/vocab/a:b>",
        "<http://example.org/vocab/end.>",
        "<urn:ex#with%20escape>",
    ] {
        assert!(
            written.contains(&format!("Class: {full}\n")),
            "{full}: {written}"
        );
    }
    // `x/y` cannot be local to `ex:`, nor to `deep:`.
    assert!(
        written.contains("Class: <http://example.org/vocab/x/y>\n"),
        "{written}"
    );
    let reread = NO_DATA.read(&written).await;
    assert_eq!(Document::new(&reread), Document::new(&events), "{written}");
}

/// As the OWL API writes them, so that a file does not change between tools.
#[tokio::test]
async fn header_iris_are_written_in_full() {
    let events = [
        prefix("ex", "http://example.org/"),
        DocumentEvent::Ontology(OntologyId::versioned(
            iri("http://example.org/onto"),
            iri("http://example.org/onto-1"),
        )),
        DocumentEvent::Import(iri("http://example.org/other")),
        axiom(Axiom::declaration(Entity::class(iri(
            "http://example.org/onto",
        )))),
        DocumentEvent::End,
    ];
    let written = write(&events).await;
    assert_eq!(
        written,
        "Prefix: ex: <http://example.org/>\n\
         Ontology: <http://example.org/onto> <http://example.org/onto-1>\n\
         Import: <http://example.org/other>\n\nClass: ex:onto\n"
    );
    let reread = NO_DATA.read(&written).await;
    assert_eq!(Document::new(&reread), Document::new(&events));
}

#[tokio::test]
async fn writes_full_iris_without_declarations_and_keeps_namespaces_full() {
    let events = vec![
        DocumentEvent::Ontology(OntologyId::anonymous()),
        axiom(Axiom::declaration(Entity::class(iri(
            "http://www.w3.org/2002/07/owl#Foo",
        )))),
        DocumentEvent::End,
    ];
    // Only the names of OWL 2 itself have a standard prefix without a
    // declaration: `tests/owl_api_names.rs`.
    assert!(
        write(&events)
            .await
            .contains("Class: <http://www.w3.org/2002/07/owl#Foo>\n")
    );
    let declared = write(&[
        prefix("p", "urn:p:"),
        DocumentEvent::Ontology(OntologyId::anonymous()),
        DocumentEvent::End,
    ])
    .await;
    assert_eq!(declared, "Prefix: p: <urn:p:>\nOntology:\n");
}

#[tokio::test]
async fn refuses_conflicting_and_duplicate_prefix_declarations() {
    let mut writer = writer();
    writer.write_event(&prefix("ex", "urn:a#")).await.unwrap();
    for (name, namespace) in [("ex", "urn:b#"), ("ex", "urn:a#")] {
        assert!(matches!(
            writer.write_event(&prefix(name, namespace)).await,
            Err(WriteError::PrefixDeclaration { .. })
        ));
    }
}

#[tokio::test]
async fn reader_expands_declared_default_and_standard_prefixes() {
    let text = "Prefix: : <urn:ex#>\nPrefix: ex: <http://example.org/vocab/>\n\
        Ontology: ex:onto\nClass: :A\n    SubClassOf: ex:B, owl:Thing\n";
    let events = NO_DATA.read(text).await;
    let expected = [
        Axiom::declaration(Entity::class(iri("urn:ex#A"))),
        Axiom::sub_class_of(class("urn:ex#A"), class("http://example.org/vocab/B")),
        Axiom::sub_class_of(
            class("urn:ex#A"),
            class("http://www.w3.org/2002/07/owl#Thing"),
        ),
    ];
    for axiom in expected {
        assert!(
            events.contains(&DocumentEvent::Axiom(Box::new(axiom.clone()))),
            "{axiom:?}"
        );
    }
    assert_eq!(
        events[2],
        DocumentEvent::Ontology(OntologyId::named(iri("http://example.org/vocab/onto")))
    );
}
