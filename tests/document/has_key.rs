use std::{future::poll_fn, num::NonZeroUsize, task::Poll};

use owl_manchester_codec::{DocumentEvent, ManchesterReader, ReadError, ReadFailure};
use tokio::io::{AsyncWriteExt, duplex};

use super::common::{class_limits, iri, limits, property_role};

#[tokio::test]
async fn has_key_builds_one_shared_axiom_with_separate_typed_property_groups() {
    use owl_structural_model::{
        Axiom, ClassExpression, Entity, KeyProperties, ObjectPropertyExpression,
    };

    let input = b"Prefix: : <urn:ex:> Ontology: Class: C
        HasKey: :age inverse :knows :knows # one mixed key
        HasKey: :age
        SubClassOf: :Parent";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 1)).with_class_expressions(
        class_limits(128, 8),
        None,
        property_role,
    );
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Prefix { .. }))
    ));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    let class = ClassExpression::named(iri("urn:ex:C"));
    for axiom in [
        Axiom::declaration(Entity::class(iri("urn:ex:C"))),
        Axiom::has_key(
            class.clone(),
            KeyProperties::try_new(
                vec![
                    ObjectPropertyExpression::inverse_of(iri("urn:ex:knows")),
                    ObjectPropertyExpression::named(iri("urn:ex:knows")),
                ],
                vec![iri("urn:ex:age")],
            )
            .unwrap(),
        ),
        Axiom::has_key(
            class.clone(),
            KeyProperties::try_new(vec![], vec![iri("urn:ex:age")]).unwrap(),
        ),
        Axiom::sub_class_of(class, ClassExpression::named(iri("urn:ex:Parent"))),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(axiom)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn has_key_waits_for_the_complete_property_list() {
    use owl_structural_model::{Axiom, ClassExpression, KeyProperties, ObjectPropertyExpression};

    let (mut writer, input) = duplex(256);
    writer
        .write_all(b"Ontology: Class: <urn:C> HasKey: <urn:ex:age> ")
        .await
        .unwrap();
    let mut reader = ManchesterReader::new(input, limits(64, 0))
        .with_class_expressions(class_limits(128, 8), None, property_role)
        .with_axiom_operand_limit(NonZeroUsize::new(2).unwrap());
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Axiom(_)))
    ));
    let mut event = std::pin::pin!(reader.next_event());
    poll_fn(|cx| {
        assert!(event.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    writer
        .write_all(b"<urn:ex:knows> Class: <urn:D>")
        .await
        .unwrap();
    let expected = Axiom::has_key(
        ClassExpression::named(iri("urn:C")),
        KeyProperties::try_new(
            vec![ObjectPropertyExpression::named(iri("urn:ex:knows"))],
            vec![iri("urn:ex:age")],
        )
        .unwrap(),
    );
    assert_eq!(
        event.await.unwrap(),
        Some(DocumentEvent::Axiom(Box::new(expected)))
    );
}

#[tokio::test]
async fn has_key_refuses_invalid_syntax_and_does_not_emit_a_partial_key() {
    for input in [
        "Ontology: Class: <urn:C> HasKey:",
        "Ontology: Class: <urn:C> HasKey: inverse",
        "Ontology: Class: <urn:C> HasKey: <urn:ex:knows> some",
    ] {
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 0))
            .with_class_expressions(class_limits(128, 8), None, property_role);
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
                    error: ReadError::Syntax { .. } | ReadError::KeywordAsName { .. },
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
    let input = b"Ontology: Class: <urn:C> HasKey: <urn:ex:knows> <urn:ex:age>";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 0))
        .with_class_expressions(class_limits(128, 8), None, property_role)
        .with_axiom_operand_limit(NonZeroUsize::new(1).unwrap());
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Axiom(_)))
    ));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::AxiomOperandLimit { limit: 1, .. },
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
async fn has_key_resolves_iris_without_guessing_or_accepting_inverse_data_properties() {
    use owl_manchester_codec::NameRole;

    let input = b"Ontology: Class: <urn:C> HasKey: <urn:both>";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 0)).with_class_expressions(
        class_limits(128, 8),
        None,
        |property, role| {
            property.as_str() == "urn:both"
                && matches!(role, NameRole::ObjectProperty | NameRole::DataProperty)
        },
    );
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Axiom(_)))
    ));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::AmbiguousPropertyRole { offset: 33, .. },
            ..
        })
    ));

    for input in [
        "Ontology: Class: <urn:C> HasKey: <urn:unknown>",
        "Ontology: Class: <urn:C> HasKey: inverse <urn:ex:age>",
    ] {
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 0))
            .with_class_expressions(class_limits(128, 8), None, property_role);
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
                    error: ReadError::UnresolvedPropertyRole { .. },
                    ..
                })
            ),
            "{input}"
        );
    }
}
