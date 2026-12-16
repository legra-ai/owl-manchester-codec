use std::{future::poll_fn, num::NonZeroUsize, task::Poll};

use iri_rfc3987::Iri;
use owl_manchester_codec::{DocumentEvent, DocumentLimits, ManchesterReader, ReadError};
use owl_structural_model::OntologyId;
use tokio::io::{AsyncWriteExt, duplex};

fn iri(text: &str) -> Iri<String> {
    Iri::parse_owned(text.to_owned()).unwrap()
}

fn limits(token_bytes: usize, prefixes: usize) -> DocumentLimits {
    DocumentLimits {
        token_bytes: NonZeroUsize::new(token_bytes).unwrap(),
        prefixes,
    }
}

#[tokio::test]
async fn streams_prefix_identity_and_import_events_in_source_order() {
    let text = "# Ontologie 🦉\r\nPrefix: : <https://example.org/> Prefix: ex: <urn:ex:>\n\
        Prefix: owl: <http://www.w3.org/2002/07/owl#>\nOntology: étude ex:v1 # version\n\
        Import: owl:Thing\nImport: <urn:package>\nImport: :local";
    let mut reader = ManchesterReader::new(text.as_bytes(), limits(80, 3));
    for (name, namespace) in [
        ("", "https://example.org/"),
        ("ex", "urn:ex:"),
        ("owl", "http://www.w3.org/2002/07/owl#"),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Prefix {
                name: name.to_owned(),
                namespace: iri(namespace),
            })
        );
    }
    assert_eq!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Ontology(OntologyId::versioned(
            iri("https://example.org/étude"),
            iri("urn:ex:v1")
        ),))
    );
    for import in [
        "http://www.w3.org/2002/07/owl#Thing",
        "urn:package",
        "https://example.org/local",
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Import(iri(import)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
    assert_eq!(reader.next_event().await.unwrap(), None);
}

#[tokio::test]
async fn accepts_anonymous_and_named_identities_and_reports_frame_boundary() {
    for (input, expected) in [
        ("Ontology:", OntologyId::anonymous()),
        (
            "Ontology:<urn:ontology>",
            OntologyId::named(iri("urn:ontology")),
        ),
    ] {
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 0));
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Ontology(expected))
        );
        assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
    }
    let mut reader = ManchesterReader::new(
        b"Ontology: EquivalentClasses: <urn:C>, <urn:D>".as_slice(),
        limits(64, 0),
    );
    assert_eq!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Ontology(OntologyId::anonymous()))
    );
    assert!(matches!(
        reader.next_event().await,
        Err(ReadError::Unsupported { offset: 10, .. })
    ));
    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
}

#[tokio::test]
async fn refuses_bad_header_syntax_and_prefix_rebinding() {
    for input in [
        "",
        "Prefix: ex: <urn:ex:>",
        "Prefix: integer: <urn:x> Ontology:",
        "Prefix: .bad: <urn:x> Ontology:",
        "Prefix: owl: <urn:changed> Ontology:",
        "Prefix: ex: <urn:x> Prefix: ex: <urn:x> Ontology:",
        "Ontology: ex:id",
        "Ontology: <relative>",
        "Ontology: <urn:broken",
        "Ontology: <urn:1> <urn:2> <urn:3>",
        "Ontology: Import:",
        "Ontology: Import: <urn:input> Prefix: ex: <urn:late>",
        "Import: <urn:early> Ontology:",
    ] {
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 4));
        loop {
            match reader.next_event().await {
                Ok(Some(DocumentEvent::End) | None) => panic!("accepted malformed header: {input}"),
                Ok(Some(_)) => {}
                Err(_) => break,
            }
        }
        assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
    }
}

#[tokio::test]
async fn guards_token_prefix_expansion_and_utf8_limits() {
    let mut reader = ManchesterReader::new(
        b"Prefix: a: <urn:a:> Prefix: b: <urn:b:> Ontology:".as_slice(),
        limits(24, 1),
    );
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Prefix { .. }))
    ));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadError::PrefixLimit { limit: 1, .. })
    ));

    let mut reader = ManchesterReader::new(b"Ontology: xsd:string".as_slice(), limits(20, 0));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadError::TokenLimit { limit: 20, .. })
    ));

    let mut reader = ManchesterReader::new(b"Ontology: <urn:\xff>".as_slice(), limits(24, 0));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadError::Utf8 { offset: 10 })
    ));

    let mut reader =
        ManchesterReader::new(b"# bad \xff comment\nOntology:".as_slice(), limits(24, 0));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadError::Utf8 { offset: 0 })
    ));
}

#[tokio::test]
async fn yields_without_eof_and_cancelled_input_leaves_the_reader_stopped() {
    let (mut writer, input) = duplex(512);
    writer
        .write_all(b"Prefix: : <urn:scope:> Ontology: Import: <urn:ready>")
        .await
        .unwrap();
    let mut reader = ManchesterReader::new(input, limits(32, 1));
    for expected in [
        DocumentEvent::Prefix {
            name: String::new(),
            namespace: iri("urn:scope:"),
        },
        DocumentEvent::Ontology(OntologyId::anonymous()),
        DocumentEvent::Import(iri("urn:ready")),
    ] {
        let mut call = std::pin::pin!(reader.next_event());
        poll_fn(|cx| {
            let Poll::Ready(result) = call.as_mut().poll(cx) else {
                panic!("reader waited after a complete event");
            };
            assert_eq!(result.unwrap().as_ref(), Some(&expected));
            Poll::Ready(())
        })
        .await;
    }
    writer.write_all(b"Import: <urn:partial").await.unwrap();
    {
        let mut call = std::pin::pin!(reader.next_event());
        poll_fn(|cx| {
            assert!(call.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
    }
    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
}

#[tokio::test]
async fn delivering_one_import_keeps_read_ahead_bounded_on_large_input() {
    use std::{cell::Cell, io, pin::Pin, task::Context};

    use tokio::io::{AsyncRead, ReadBuf};

    struct Metered<'a> {
        input: &'a [u8],
        bytes_read: &'a Cell<usize>,
    }

    impl AsyncRead for Metered<'_> {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
            buffer: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            let len = self.input.len().min(buffer.remaining());
            buffer.put_slice(&self.input[..len]);
            self.input = &self.input[len..];
            self.bytes_read.set(self.bytes_read.get() + len);
            Poll::Ready(Ok(()))
        }
    }

    let input = format!("Ontology: {}", "Import: <urn:next>\n".repeat(50_000));
    let bytes_read = Cell::new(0);
    let source = Metered {
        input: input.as_bytes(),
        bytes_read: &bytes_read,
    };
    let mut reader = ManchesterReader::new(source, limits(24, 0));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert_eq!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Import(iri("urn:next")))
    );
    assert!(bytes_read.get() <= ManchesterReader::<Metered<'_>>::READ_AHEAD_BYTES);
}

#[tokio::test]
async fn streams_all_named_frame_kinds_as_structural_declarations() {
    use owl_structural_model::{Axiom, Entity, EntityKind, OwlDatatype};

    let text = b"Prefix: : <urn:example:> Ontology: Import: <urn:dependency>
        Class: Person ObjectProperty: :knows DataProperty: :age
        AnnotationProperty: rdfs:label Individual: <urn:pat> Datatype: integer
        Datatype: :Code Class: Person";
    let mut reader = ManchesterReader::new(text.as_slice(), limits(80, 1));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Prefix { .. }))
    ));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert_eq!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Import(iri("urn:dependency")))
    );
    for (kind, name) in [
        (EntityKind::Class, "urn:example:Person"),
        (EntityKind::ObjectProperty, "urn:example:knows"),
        (EntityKind::DataProperty, "urn:example:age"),
        (
            EntityKind::AnnotationProperty,
            "http://www.w3.org/2000/01/rdf-schema#label",
        ),
        (EntityKind::NamedIndividual, "urn:pat"),
        (EntityKind::Datatype, OwlDatatype::Integer.as_str()),
        (EntityKind::Datatype, "urn:example:Code"),
        (EntityKind::Class, "urn:example:Person"),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(Axiom::declaration(
                Entity::new(kind, iri(name))
            ),)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
    assert_eq!(reader.next_event().await.unwrap(), None);
}

#[tokio::test]
async fn yields_a_frame_declaration_before_its_following_clause_arrives() {
    use owl_structural_model::{Axiom, Entity};

    let (mut writer, input) = duplex(256);
    writer
        .write_all(b"Ontology: Class: <urn:Person>")
        .await
        .unwrap();
    let mut reader = ManchesterReader::new(input, limits(64, 0));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    {
        let mut call = std::pin::pin!(reader.next_event());
        poll_fn(|cx| {
            let Poll::Ready(result) = call.as_mut().poll(cx) else {
                panic!("reader waited for the next frame clause or EOF");
            };
            assert_eq!(
                result.unwrap(),
                Some(DocumentEvent::Axiom(Box::new(Axiom::declaration(
                    Entity::class(iri("urn:Person"))
                ),)))
            );
            Poll::Ready(())
        })
        .await;
    }
    writer
        .write_all(b" DisjointUnionOf: <urn:Thing>, <urn:Other>")
        .await
        .unwrap();
    assert!(
        matches!(reader.next_event().await, Err(ReadError::Unsupported { keyword, .. }) if keyword == "DisjointUnionOf:")
    );
    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
}

#[tokio::test]
async fn refuses_missing_frame_names_late_imports_and_anonymous_individuals() {
    for input in [
        "Ontology: Class:",
        "Ontology: Class: integer",
        "Ontology: Datatype: <relative>",
        "Ontology: Class: Class: <urn:second>",
        "Ontology: Class: <urn:C> Import: <urn:late>",
        "Ontology: Datatype: <urn:d> SubClassOf: <urn:C>",
    ] {
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 0));
        assert!(matches!(
            reader.next_event().await,
            Ok(Some(DocumentEvent::Ontology(_)))
        ));
        loop {
            match reader.next_event().await {
                Ok(Some(DocumentEvent::Axiom(_))) => {}
                Err(ReadError::Syntax { .. }) => break,
                result => panic!("{input}: unexpected event {result:?}"),
            }
        }
        assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
    }
    let mut reader = ManchesterReader::new(b"Ontology: Individual: _:b".as_slice(), limits(64, 0));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert!(
        matches!(reader.next_event().await, Err(ReadError::Unsupported { keyword, .. }) if keyword == "Individual:")
    );
}

#[tokio::test]
async fn maps_each_named_class_clause_item_to_its_own_owl_axiom() {
    use owl_structural_model::{Axiom, ClassExpression, Entity};

    let input = b"Prefix: : <urn:ex:> Ontology: Class: Child
        SubClassOf: Person, <urn:Thing> EquivalentTo: :Kid, :Young
        DisjointWith: Adult, :Other # new frame
        Class: Guardian SubClassOf: Person";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 1));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Prefix { .. }))
    ));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    let class = |name| ClassExpression::named(iri(name));
    let child = class("urn:ex:Child");
    for expected in [
        Axiom::declaration(Entity::class(iri("urn:ex:Child"))),
        Axiom::sub_class_of(child.clone(), class("urn:ex:Person")),
        Axiom::sub_class_of(child.clone(), class("urn:Thing")),
        Axiom::equivalent_classes(vec![child.clone(), class("urn:ex:Kid")]).unwrap(),
        Axiom::equivalent_classes(vec![child.clone(), class("urn:ex:Young")]).unwrap(),
        Axiom::disjoint_classes(vec![child.clone(), class("urn:ex:Adult")]).unwrap(),
        Axiom::disjoint_classes(vec![child, class("urn:ex:Other")]).unwrap(),
        Axiom::declaration(Entity::class(iri("urn:ex:Guardian"))),
        Axiom::sub_class_of(class("urn:ex:Guardian"), class("urn:ex:Person")),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(expected)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn streams_a_named_clause_operand_before_the_next_item_is_sent() {
    use owl_structural_model::{Axiom, ClassExpression};

    let (mut writer, input) = duplex(256);
    writer
        .write_all(b"Ontology: Class: <urn:Child> SubClassOf: <urn:Parent>,")
        .await
        .unwrap();
    let mut reader = ManchesterReader::new(input, limits(64, 0));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Axiom(_)))
    ));
    {
        let mut call = std::pin::pin!(reader.next_event());
        poll_fn(|cx| {
            let Poll::Ready(result) = call.as_mut().poll(cx) else {
                panic!("reader waited for later items");
            };
            assert_eq!(
                result.unwrap(),
                Some(DocumentEvent::Axiom(Box::new(Axiom::sub_class_of(
                    ClassExpression::named(iri("urn:Child")),
                    ClassExpression::named(iri("urn:Parent")),
                ))))
            );
            Poll::Ready(())
        })
        .await;
    }
    writer.shutdown().await.unwrap();
    assert!(matches!(
        reader.next_event().await,
        Err(ReadError::Syntax { .. })
    ));
    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
}

#[tokio::test]
async fn refuses_complex_or_annotated_operands_without_emitting_a_weaker_axiom() {
    for input in [
        "Ontology: Class: <urn:C> SubClassOf: <urn:B> and <urn:A>",
        "Ontology: Class: <urn:C> SubClassOf: <urn:p> some <urn:B>",
        "Ontology: Class: <urn:C> EquivalentTo: (<urn:B>)",
        "Ontology: Class: <urn:C> EquivalentTo: {<urn:B>}",
        "Ontology: Class: <urn:C> EquivalentTo: not <urn:B>",
        "Ontology: Class: <urn:C> DisjointWith: Annotations: rdfs:label \"comment\" <urn:B>",
    ] {
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 0));
        assert!(matches!(
            reader.next_event().await,
            Ok(Some(DocumentEvent::Ontology(_)))
        ));
        assert!(matches!(
            reader.next_event().await,
            Ok(Some(DocumentEvent::Axiom(_)))
        ));
        assert!(
            matches!(
                reader.next_event().await,
                Err(ReadError::Unsupported { .. })
            ),
            "{input}"
        );
        assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
    }
    for input in [
        "Ontology: Class: <urn:C> SubClassOf:",
        "Ontology: Class: <urn:C> SubClassOf: , <urn:A>",
        "Ontology: Class: <urn:C> SubClassOf: <urn:B> <urn:A>",
        "Ontology: Class: <urn:C> SubClassOf: <urn:B>, EquivalentTo: <urn:A>",
    ] {
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 0));
        loop {
            match reader.next_event().await {
                Ok(Some(DocumentEvent::Ontology(_) | DocumentEvent::Axiom(_))) => {}
                Err(ReadError::Syntax { .. }) => break,
                result => panic!("{input}: {result:?}"),
            }
        }
        assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
    }
}
