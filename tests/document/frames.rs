use std::{future::poll_fn, task::Poll};

use owl_manchester_codec::{DocumentEvent, ManchesterReader, ReadError, ReadFailure};
use tokio::io::{AsyncWriteExt, duplex};

use super::common::{iri, limits};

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
    writer.write_all(b" HasKey: <urn:key>").await.unwrap();
    assert!(
        matches!(reader.next_event().await, Err(ReadFailure { error: ReadError::Unsupported { keyword, .. }, .. }) if keyword == "HasKey:")
    );
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::Stopped,
            ..
        })
    ));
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
                Err(ReadFailure {
                    error: ReadError::Syntax { .. } | ReadError::KeywordAsName { .. },
                    ..
                }) => break,
                result => panic!("{input}: unexpected event {result:?}"),
            }
        }
        assert!(matches!(
            reader.next_event().await,
            Err(ReadFailure {
                error: ReadError::Stopped,
                ..
            })
        ));
    }
    let mut reader = ManchesterReader::new(b"Ontology: Individual: _:b".as_slice(), limits(64, 0));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert!(
        matches!(reader.next_event().await, Err(ReadFailure { error: ReadError::Unsupported { keyword, .. }, .. }) if keyword == "Individual:")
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
        Err(ReadFailure {
            error: ReadError::Syntax { .. },
            ..
        })
    ));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::Stopped,
            ..
        })
    ));
}

#[tokio::test]
async fn refuses_complex_or_annotated_operands_without_emitting_a_weaker_axiom() {
    for input in [
        "Ontology: Class: <urn:C> SubClassOf: <urn:B> and <urn:A>",
        "Ontology: Class: <urn:C> SubClassOf: <urn:p> some <urn:B>",
        "Ontology: Class: <urn:C> EquivalentTo: (<urn:B>)",
        "Ontology: Class: <urn:C> EquivalentTo: {<urn:B>}",
        "Ontology: Class: <urn:C> EquivalentTo: not <urn:B>",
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
                Err(ReadFailure {
                    error: ReadError::Unsupported { .. },
                    ..
                })
            ),
            "{input}"
        );
        assert!(matches!(
            reader.next_event().await,
            Err(ReadFailure {
                error: ReadError::Stopped,
                ..
            })
        ));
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
                Err(ReadFailure {
                    error: ReadError::Syntax { .. },
                    ..
                }) => break,
                result => panic!("{input}: {result:?}"),
            }
        }
        assert!(matches!(
            reader.next_event().await,
            Err(ReadFailure {
                error: ReadError::Stopped,
                ..
            })
        ));
    }
}
