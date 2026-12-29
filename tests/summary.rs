//! The name, imports and declarations of a document, read in one pass.

mod outcome;

use outcome::{EVERYTHING, Pieces, iri, size};
use owl_manchester_codec::{
    DeclarationFacts, DocumentEvent, DocumentLimits, DocumentSummary, ImportIri, ManchesterReader,
    MemoryBudget, OntologyHeader, ReadError, ReadFailure,
};
use owl_structural_model::{EntityKind, OntologyId};

const HELD: usize = 1 << 20;

fn limits() -> DocumentLimits {
    DocumentLimits {
        token_bytes: size(4096),
        prefixes: 8,
    }
}

fn plain(document: &[u8], size: usize) -> ManchesterReader<Pieces<'_>> {
    let source = Pieces {
        rest: document,
        size,
    };
    ManchesterReader::new(source, limits())
}

async fn summary(document: &str) -> DocumentSummary<DeclarationFacts> {
    let mut reader = plain(document.as_bytes(), 7);
    let summary = reader.summary(size(HELD)).await.unwrap();
    assert!(matches!(reader.next_event().await, Ok(None)));
    assert_eq!(reader.event_position(), None);
    summary
}

/// What the events of the whole document say.
async fn read(document: &str) -> DocumentSummary<DeclarationFacts> {
    let mut reader = outcome::reader(document.as_bytes(), 4096, limits());
    let mut id = OntologyId::anonymous();
    let mut imports = Vec::new();
    let mut declared = DeclarationFacts::new();
    while let Some(event) = reader.next_event().await.unwrap() {
        match event {
            DocumentEvent::Ontology(name) => id = name,
            DocumentEvent::Import(import) => imports.push(ImportIri::new(import)),
            DocumentEvent::Axiom(axiom) => declared.observe(&axiom),
            _ => {}
        }
    }
    DocumentSummary::new(OntologyHeader::new(id, imports), declared)
}

/// The summary is what the reader gives, whatever the reads of the source.
#[tokio::test]
async fn the_summary_is_what_the_reader_gives() {
    let expected = read(EVERYTHING).await;
    assert!(expected.header().imports().len() > 0 && expected.declarations().len() > 3);
    for (budget, piece) in [(512, 1), (512, 61), (1 << 16, usize::MAX)] {
        let mut reader = plain(EVERYTHING.as_bytes(), piece)
            .with_memory_budget(MemoryBudget::new(budget))
            .unwrap();
        assert_eq!(reader.summary(size(HELD)).await.unwrap(), expected);
    }
}

/// Section 2.1 of the Manchester syntax: the name and the version are
/// optional, and all imports stand before the annotations.
#[tokio::test]
async fn every_form_of_the_header_is_read() {
    for document in [
        "Ontology:",
        "Ontology: Class: owl:Thing",
        "Ontology: Import: <urn:a>",
        "Ontology: <urn:o>",
        "Ontology: <urn:o> Annotations: rdfs:label \"Import: <urn:no>\"",
        "Ontology: <urn:o> <urn:v> DisjointClasses: owl:Thing, owl:Nothing",
        "Prefix: : <urn:e:> Ontology: :o :v Import: <urn:b> Import: :a Import: <urn:b>\n\
         Annotations: rdfs:label \"x\" Class: :A",
    ] {
        assert_eq!(summary(document).await, read(document).await, "{document}");
    }
}

/// Section 2.5: each frame about a name declares it, with the kind of the
/// frame; an anonymous individual is not declared.
#[tokio::test]
async fn every_kind_of_frame_declares() {
    let document = "Prefix: : <urn:e:> Ontology:\n\
        Individual: _:b Types: Class1 Individual: i Facts: p _:b\n\
        # Class: comment\n\
        Class: both Annotations: rdfs:comment \"Class: text\" SubClassOf: used\n\
        Datatype: t Datatype: integer AnnotationProperty: n\n\
        ObjectProperty: p DataProperty: d ObjectProperty: both\n\
        DifferentIndividuals: i, other";
    let summary = summary(document).await;
    assert_eq!(summary, read(document).await);
    let declared = summary.declarations();
    assert_eq!(declared.len(), 7);
    let both = declared.kinds_of(&iri("urn:e:both"));
    assert!(both.contains(EntityKind::Class) && both.contains(EntityKind::ObjectProperty));
    let integer = iri("http://www.w3.org/2001/XMLSchema#integer");
    assert!(declared.kinds_of(&integer).contains(EntityKind::Datatype));
}

/// The declarations are enough for the second pass.
#[tokio::test]
async fn the_second_pass_can_use_the_summary() {
    let document = "Prefix: : <urn:e:> Ontology: Class: A SubClassOf: p some B ObjectProperty: p";
    let (_, declared, passed_over) = summary(document).await.split();
    assert!(passed_over.is_nothing(), "{passed_over}");
    let mut reader = plain(document.as_bytes(), 7).with_declared_properties(
        outcome::expression_limits(),
        None,
        declared,
    );
    let mut events = 0;
    while reader.next_event().await.unwrap().is_some() {
        events += 1;
    }
    assert_eq!(events, 6);
}

/// The errors, with their place, are those of the reader.
#[tokio::test]
async fn errors_are_those_of_the_reader() {
    for document in [
        "",
        "Class: A",
        "Ontology: <urn:o> Import:",
        "Ontology: <urn:o> Import: x:a",
        "Ontology:\nClass:",
        "Ontology:\nClass: x:p",
        "Prefix: : <urn:e:>\nOntology:\n\nIndividual: \"p\"",
        "Prefix: : <urn:e:>\nOntology:\nClass: _:p",
        "Prefix: : <urn:e:>\nOntology:\nDatatype: some",
        "Prefix: : <urn:e:>\nOntology:\nClass: A Rule: A(?x) -> B(?x)",
        "Ontology: Annotations: rdfs:label \"open\n",
        "Prefix: : <urn:e:>\nOntology:\nClass: (A)",
        "Prefix: : <urn:e:>\nOntology:\nClass: Annotations: rdfs:label \"x\" A",
    ] {
        let mut first = plain(document.as_bytes(), 2);
        let failure = first.summary(size(HELD)).await.unwrap_err();
        let mut reader = plain(document.as_bytes(), 2);
        let expected = loop {
            match reader.next_event().await {
                Ok(event) => assert!(event.is_some(), "{document}"),
                Err(error) => break error,
            }
        };
        assert_eq!(
            format!("{failure:?}"),
            format!("{expected:?}"),
            "{document}"
        );
        assert!(failure.position.is_some(), "{document}");
        assert!(matches!(
            first.summary(size(HELD)).await,
            Err(ReadFailure {
                error: ReadError::Stopped,
                ..
            })
        ));
    }
}

/// An import, and an entity once, counts with its text and 256 bytes.
#[tokio::test]
async fn what_is_held_has_a_limit() {
    let document = "Prefix: : <urn:e:>\nOntology: Import: <urn:e:i>\n\
        Class: A Class: A ObjectProperty: A\nIndividual: z";
    let held = 3 * ("urn:e:A".len() + 256);
    let mut reader = plain(document.as_bytes(), 5);
    assert!(reader.summary(size(held)).await.is_ok());
    for (held, last, line) in [(held - 1, "z", 4), (262, "<urn:e:i>", 2)] {
        let mut reader = plain(document.as_bytes(), 5);
        let error = reader.summary(size(held)).await.unwrap_err();
        let offset = document.rfind(last).unwrap();
        assert!(
            matches!(error.error, ReadError::DeclaredPropertiesLimit { limit, offset: at }
                if limit == held && at == offset),
            "{error:?}"
        );
        assert_eq!(error.position.unwrap().line().get(), line);
    }
}

/// A reader that already gave the name of the ontology cannot give it again.
#[tokio::test]
async fn a_summary_needs_the_start_of_the_document() {
    let document = "Prefix: : <urn:e:> Ontology: <urn:o> Class: A";
    for (events, enough) in [(0, true), (1, true), (2, false), (3, false)] {
        let mut reader = plain(document.as_bytes(), 3);
        for _ in 0..events {
            reader.next_event().await.unwrap().unwrap();
        }
        match reader.summary(size(HELD)).await {
            Ok(_) => assert!(enough, "after {events} events"),
            Err(failure) => {
                assert!(!enough, "after {events} events: {failure}");
                assert!(matches!(failure.error, ReadError::Syntax { .. }));
            }
        }
    }
}
