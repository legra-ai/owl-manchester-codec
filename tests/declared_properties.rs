//! The properties that the frames of a document declare, read before the
//! document itself.

mod outcome;

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use outcome::{EVERYTHING, Pieces, expression_limits, iri, size};
use owl_manchester_codec::{
    DeclarationFacts, DocumentEvent, DocumentLimits, ManchesterReader, MemoryBudget, ReadError,
    ReadFailure,
};
use owl_structural_model::{Axiom, EntityKind};
use tokio::io::{AsyncRead, ReadBuf};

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

async fn declared(document: &str) -> DeclarationFacts {
    let mut reader = plain(document.as_bytes(), 7);
    let declared = reader.declared_properties(size(HELD)).await.unwrap();
    assert!(matches!(reader.next_event().await, Ok(None)));
    assert_eq!(reader.event_position(), None);
    declared
}

/// Whether `property` is an object, data and annotation property.
fn of(declared: &DeclarationFacts, property: &str) -> [bool; 3] {
    let kinds = declared.kinds_of(&iri(property));
    [
        EntityKind::ObjectProperty,
        EntityKind::DataProperty,
        EntityKind::AnnotationProperty,
    ]
    .map(|kind| kinds.contains(kind))
}

const OBJECT: [bool; 3] = [true, false, false];
const DATA: [bool; 3] = [false, true, false];
const ANNOTATION: [bool; 3] = [false, false, true];
const NONE: [bool; 3] = [false; 3];

/// Section 2.5 of the Manchester syntax: the kind of a property follows from
/// its frame, which can come after the use.
#[tokio::test]
async fn a_property_can_be_declared_after_its_use() {
    let document = "Prefix: : <urn:e:>\nOntology:\n\
        Class: A SubClassOf: p some B, d some integer[< 5] HasKey: p d\n\
        Individual: i Facts: p j, d true\n\
        EquivalentProperties: d, f\n\
        ObjectProperty: p DataProperty: d DataProperty: f";
    let first = declared(document).await;
    let mut refused = plain(document.as_bytes(), 7);
    let error = loop {
        match refused.next_event().await {
            Ok(event) => assert!(event.is_some()),
            Err(error) => break error,
        }
    };
    assert!(
        matches!(error.error, ReadError::Unsupported { .. }),
        "{error:?}"
    );
    assert_eq!(count(document, first).await, 14);
}

/// The events of `document`, whose properties are `declared`.
async fn count(document: &str, declared: DeclarationFacts) -> usize {
    let mut reader =
        plain(document.as_bytes(), 7).with_declared_properties(expression_limits(), None, declared);
    let mut events = 0;
    while reader.next_event().await.unwrap().is_some() {
        events += 1;
    }
    events
}

/// Names and texts that look like a frame are none.
#[tokio::test]
async fn only_frames_declare() {
    let document = "Prefix: : <urn:e:>\nOntology: <urn:o>\n\
        # ObjectProperty: a\n\
        Annotations: rdfs:comment \"\nObjectProperty: b \\\" DataProperty: c\"@en\n\
        AnnotationProperty: n Annotations: rdfs:comment \"x\" Range: xsd:string\n\
        Class: ObjectPropertyX SubClassOf: q some ({d}), e only integer[>= 1, <= 5]\n\
        Datatype: t EquivalentTo: string[pattern \"[a<\"^^<http://www.w3.org/2001/XMLSchema#string>]\n\
        ObjectProperty: <urn:full> Domain: g\n\
        DataProperty: both ObjectProperty: both # again\n ObjectProperty: both";
    let declared = declared(document).await;
    for name in ["a", "b", "c", "d", "e", "q", "g", "t", "ObjectPropertyX"] {
        assert_eq!(of(&declared, &format!("urn:e:{name}")), NONE, "{name}");
    }
    assert_eq!(of(&declared, "urn:full"), OBJECT);
    assert_eq!(of(&declared, "urn:e:n"), ANNOTATION);
    assert_eq!(of(&declared, "urn:e:both"), [true, true, false]);
}

/// Table 5 of the OWL 2 structural specification: these are declared in every
/// ontology.
#[tokio::test]
async fn built_in_properties_need_no_frame() {
    let document = "Ontology: Class: owl:Nothing SubClassOf: \
        owl:topObjectProperty some owl:Thing, owl:bottomObjectProperty some owl:Thing, \
        owl:topDataProperty some xsd:string, owl:bottomDataProperty some xsd:string";
    let declared = declared(document).await;
    assert!(declared.is_empty());
    assert_eq!(count(document, declared).await, 7);
}

/// The first pass finds what the declarations of the reader say, whatever the
/// reads of the source.
#[tokio::test]
async fn the_pass_finds_what_the_reader_declares() {
    let mut expected = Vec::new();
    let mut reader = outcome::reader(EVERYTHING.as_bytes(), 4096, limits());
    while let Some(event) = reader.next_event().await.unwrap() {
        if let DocumentEvent::Axiom(axiom) = event
            && let Axiom::Declaration { entity, .. } = *axiom
        {
            let role = match entity.kind() {
                EntityKind::ObjectProperty => OBJECT,
                EntityKind::DataProperty => DATA,
                EntityKind::AnnotationProperty => ANNOTATION,
                _ => NONE,
            };
            expected.push((entity.iri().to_string(), role));
        }
    }
    assert!(expected.iter().any(|(_, role)| *role == DATA));
    for (budget, piece) in [(512, 1), (512, 61), (1 << 16, usize::MAX)] {
        let mut reader = plain(EVERYTHING.as_bytes(), piece)
            .with_memory_budget(MemoryBudget::new(budget))
            .unwrap();
        let declared = reader.declared_properties(size(HELD)).await.unwrap();
        for (iri, role) in &expected {
            assert_eq!(of(&declared, iri), *role, "{iri}");
        }
    }
}

/// After some events, the pass is over the rest of the document.
#[tokio::test]
async fn the_pass_can_start_later() {
    let document = "Prefix: : <urn:e:> Ontology: ObjectProperty: p DataProperty: d Range: string";
    for (events, expected) in [
        (0, [OBJECT, DATA]),
        (2, [OBJECT, DATA]),
        (3, [NONE, DATA]),
        (4, [NONE, NONE]),
        (6, [NONE, NONE]),
    ] {
        let mut reader = plain(document.as_bytes(), 3);
        for _ in 0..events {
            reader.next_event().await.unwrap().unwrap();
        }
        let declared = reader.declared_properties(size(HELD)).await.unwrap();
        let found = ["urn:e:p", "urn:e:d"].map(|name| of(&declared, name));
        assert_eq!(found, expected, "after {events} events");
    }
}

/// The errors, with their place, are those of the reader.
#[tokio::test]
async fn errors_are_those_of_the_reader() {
    for document in [
        "",
        "Class: A",
        "Prefix: : <urn:e:> Prefix: : <urn:f:> Ontology:",
        "Ontology:\nObjectProperty:",
        "Ontology:\nObjectProperty: x:p",
        "Prefix: : <urn:e:>\nOntology:\n\nDataProperty: \"p\"",
        "Prefix: : <urn:e:>\nOntology:\nDataProperty: _:p",
        "Ontology: Annotations: rdfs:label \"open\n",
        "Prefix: : <urn:e:>\nOntology:\nClass: A SubClassOf: B,\n ^",
    ] {
        let mut first = plain(document.as_bytes(), 2);
        let failure = first.declared_properties(size(HELD)).await.unwrap_err();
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
        let again = first.declared_properties(size(HELD)).await;
        assert!(matches!(
            again,
            Err(ReadFailure {
                error: ReadError::Stopped,
                ..
            })
        ));
    }
}

/// A name counts with its text and 256 bytes, and once.
#[tokio::test]
async fn what_is_held_has_a_limit() {
    let document = "Prefix: : <urn:e:>\nOntology:\nObjectProperty: p\n\
        ObjectProperty: p DataProperty: p\nClass: A\nDataProperty: q";
    let held = 2 * ("urn:e:p".len() + 256);
    let mut reader = plain(document.as_bytes(), 5);
    assert!(reader.declared_properties(size(held)).await.is_ok());
    let mut reader = plain(document.as_bytes(), 5);
    let error = reader
        .declared_properties(size(held - 1))
        .await
        .unwrap_err();
    let offset = document.rfind('q').unwrap();
    assert!(
        matches!(error.error, ReadError::DeclaredPropertiesLimit { limit, offset: at }
            if limit == held - 1 && at == offset),
        "{error:?}"
    );
    assert_eq!(error.position.unwrap().line().get(), 6);
}

/// Pending once, before the second read.
struct Halting(u8);

impl AsyncRead for Halting {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        self.0 += 1;
        match self.0 {
            1 => buffer.put_slice(b"Ontology: ObjectProperty: "),
            2 => return Poll::Pending,
            _ => {}
        }
        Poll::Ready(Ok(()))
    }
}

fn is_send<F: Future + Send>(future: F) -> F {
    future
}

#[tokio::test]
async fn a_dropped_pass_stops_the_reader() {
    let mut reader = ManchesterReader::new(Halting(0), limits());
    {
        let pass = pin!(is_send(reader.declared_properties(size(HELD))));
        let mut context = Context::from_waker(Waker::noop());
        assert!(pass.poll(&mut context).is_pending());
    }
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::Stopped,
            ..
        })
    ));
}
