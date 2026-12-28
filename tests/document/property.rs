use std::{future::poll_fn, num::NonZeroUsize, task::Poll};

use owl_manchester_codec::{DocumentEvent, ManchesterReader, ReadError, ReadFailure};
use tokio::io::{AsyncWriteExt, duplex};

use super::common::{class_limits, iri, limits, property_role};

#[tokio::test]
async fn streams_domains_and_ranges_for_both_property_frame_types() {
    use owl_structural_model::{
        Axiom, ClassExpression, Entity, ObjectPropertyExpression, OwlDatatype, UnaryDataRange,
    };

    let input = b"Ontology: ObjectProperty: <urn:knows>
        Domain: <urn:Agent>, <urn:Actor> Range: <urn:Person>
        DataProperty: <urn:age> Domain: <urn:Person>
        Range: integer, <urn:ageDatatype>";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 0));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    let knows = ObjectPropertyExpression::named(iri("urn:knows"));
    let age = iri("urn:age");
    let named = |name| ClassExpression::named(iri(name));
    for axiom in [
        Axiom::declaration(Entity::object_property(iri("urn:knows"))),
        Axiom::object_property_domain(knows.clone(), named("urn:Agent")),
        Axiom::object_property_domain(knows.clone(), named("urn:Actor")),
        Axiom::object_property_range(knows, named("urn:Person")),
        Axiom::declaration(Entity::data_property(age.clone())),
        Axiom::data_property_domain(age.clone(), named("urn:Person")),
        Axiom::data_property_range(
            age.clone(),
            UnaryDataRange::datatype(iri(OwlDatatype::Integer.as_str())),
        ),
        Axiom::data_property_range(age, UnaryDataRange::datatype(iri("urn:ageDatatype"))),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(axiom)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn streams_complex_property_operands_without_waiting_for_later_operands() {
    use owl_manchester_codec::{Name, NameRole, parse_data_range};
    use owl_structural_model::{Axiom, ClassExpression, ObjectPropertyExpression};

    let (mut writer, input) = duplex(512);
    writer
        .write_all(b"Ontology: ObjectProperty: <urn:ex:knows> Domain: not (<urn:A> or <urn:B>),")
        .await
        .unwrap();
    let mut reader = ManchesterReader::new(input, limits(64, 0)).with_class_expressions(
        class_limits(256, 12),
        None,
        property_role,
    );
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Axiom(_)))
    ));
    {
        let mut event = std::pin::pin!(reader.next_event());
        poll_fn(|cx| {
            let Poll::Ready(result) = event.as_mut().poll(cx) else {
                panic!("reader waited for second domain")
            };
            let union = ClassExpression::object_union_of(vec![
                ClassExpression::named(iri("urn:A")),
                ClassExpression::named(iri("urn:B")),
            ])
            .unwrap();
            assert_eq!(
                result.unwrap(),
                Some(DocumentEvent::Axiom(Box::new(
                    Axiom::object_property_domain(
                        ObjectPropertyExpression::named(iri("urn:ex:knows")),
                        ClassExpression::object_complement_of(union),
                    )
                )))
            );
            Poll::Ready(())
        })
        .await;
    }
    writer
        .write_all(b" <urn:C> DataProperty: <urn:ex:age> Range: integer[>= 1, < 9] or {0, 10}")
        .await
        .unwrap();
    writer.shutdown().await.unwrap();
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Axiom(_)))
    ));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Axiom(_)))
    ));
    let expected = parse_data_range(
        "integer[>= 1, < 9] or {0, 10}",
        class_limits(256, 12),
        |name, role| {
            assert_eq!(role, NameRole::Datatype);
            match name {
                Name::Full(value) => Some(iri(value.as_str())),
                Name::Short(_) => None,
            }
        },
    )
    .unwrap();
    assert_eq!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Axiom(Box::new(Axiom::data_property_range(
            iri("urn:ex:age"),
            owl_structural_model::UnaryDataRange::try_new(expected).unwrap()
        ),)))
    );
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn refuses_unfinished_annotated_and_unconfigured_property_operands() {
    for input in [
        "Ontology: ObjectProperty: <urn:p> Range: <urn:A> or <urn:B>",
        "Ontology: DataProperty: <urn:p> Range: integer[>= 1]",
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
    let input = "Ontology: DataProperty: <urn:p> Range: integer or";
    let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 0)).with_class_expressions(
        class_limits(128, 8),
        None,
        property_role,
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
            error: ReadError::DataRange { .. },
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
async fn maps_property_frame_relations_without_losing_inverse_operands() {
    use owl_structural_model::{
        Axiom, Entity, ObjectPropertyExpression, SubObjectPropertyExpression,
    };

    let input = b"Ontology: ObjectProperty: <urn:p>
        SubPropertyOf: <urn:q>, inverse <urn:r> EquivalentTo: <urn:e>
        DisjointWith: inverse <urn:d> InverseOf: <urn:i>
        DataProperty: <urn:dp> SubPropertyOf: <urn:q>
        EquivalentTo: <urn:e> DisjointWith: <urn:d>, <urn:r>";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 0));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    let p = iri("urn:dp");
    let object = |name| ObjectPropertyExpression::named(iri(name));
    let inverse = |name| ObjectPropertyExpression::inverse_of(iri(name));
    let sub = SubObjectPropertyExpression::Property(object("urn:p"));
    for axiom in [
        Axiom::declaration(Entity::object_property(iri("urn:p"))),
        Axiom::sub_object_property_of(sub.clone(), object("urn:q")),
        Axiom::sub_object_property_of(sub, inverse("urn:r")),
        Axiom::equivalent_object_properties(vec![object("urn:p"), object("urn:e")]).unwrap(),
        Axiom::disjoint_object_properties(vec![object("urn:p"), inverse("urn:d")]).unwrap(),
        Axiom::inverse_object_properties(object("urn:p"), object("urn:i")),
        Axiom::declaration(Entity::data_property(p.clone())),
        Axiom::sub_data_property_of(p.clone(), iri("urn:q")),
        Axiom::equivalent_data_properties(vec![p.clone(), iri("urn:e")]).unwrap(),
        Axiom::disjoint_data_properties(vec![p.clone(), iri("urn:d")]).unwrap(),
        Axiom::disjoint_data_properties(vec![p, iri("urn:r")]).unwrap(),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(axiom)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn maps_all_object_characteristics_and_data_functionality() {
    use owl_structural_model::{Axiom, Entity, ObjectPropertyExpression};

    let input = b"Ontology: ObjectProperty: <urn:p>
        Characteristics: Functional, InverseFunctional, Reflexive, Irreflexive,
          Symmetric, Asymmetric, Transitive
        DataProperty: <urn:q> Characteristics: Functional";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 0));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    let p = ObjectPropertyExpression::named(iri("urn:p"));
    for axiom in [
        Axiom::declaration(Entity::object_property(iri("urn:p"))),
        Axiom::functional_object_property(p.clone()),
        Axiom::inverse_functional_object_property(p.clone()),
        Axiom::reflexive_object_property(p.clone()),
        Axiom::irreflexive_object_property(p.clone()),
        Axiom::symmetric_object_property(p.clone()),
        Axiom::asymmetric_object_property(p.clone()),
        Axiom::transitive_object_property(p),
        Axiom::declaration(Entity::data_property(iri("urn:q"))),
        Axiom::functional_data_property(iri("urn:q")),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(axiom)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn preserves_order_and_waits_for_the_complete_chain() {
    use owl_structural_model::{
        Axiom, ObjectPropertyChain, ObjectPropertyExpression, SubObjectPropertyExpression,
    };

    let (mut writer, input) = duplex(256);
    writer
        .write_all(
            b"Ontology: ObjectProperty: <urn:p> SubPropertyChain: <urn:a> o inverse <urn:b> o ",
        )
        .await
        .unwrap();
    let mut reader = ManchesterReader::new(input, limits(64, 0))
        .with_axiom_operand_limit(NonZeroUsize::new(3).unwrap());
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
    writer.write_all(b"<urn:a> Range: <urn:C>").await.unwrap();
    let axiom = Axiom::sub_object_property_of(
        SubObjectPropertyExpression::Chain(
            ObjectPropertyChain::try_new(vec![
                ObjectPropertyExpression::named(iri("urn:a")),
                ObjectPropertyExpression::inverse_of(iri("urn:b")),
                ObjectPropertyExpression::named(iri("urn:a")),
            ])
            .unwrap(),
        ),
        ObjectPropertyExpression::named(iri("urn:p")),
    );
    assert_eq!(
        event.await.unwrap(),
        Some(DocumentEvent::Axiom(Box::new(axiom)))
    );
    writer.shutdown().await.unwrap();
}

#[tokio::test]
async fn refuses_partial_chains_annotated_relations_and_invalid_characteristics() {
    for input in [
        "Ontology: ObjectProperty: <urn:p> SubPropertyChain: <urn:a>",
        "Ontology: ObjectProperty: <urn:p> SubPropertyChain: <urn:a> o",
        "Ontology: ObjectProperty: <urn:p> SubPropertyChain: <urn:a>, <urn:b>",
        "Ontology: ObjectProperty: <urn:p> Characteristics: functional",
        "Ontology: DataProperty: <urn:p> Characteristics: InverseFunctional",
        "Ontology: DataProperty: <urn:p> Characteristics: Functional, Functional",
        "Ontology: DataProperty: <urn:p> SubPropertyOf: inverse <urn:q>",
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
                    error: ReadError::Syntax { .. },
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
    let input = b"Ontology: ObjectProperty: <urn:p> SubPropertyChain: <urn:a> o <urn:b> o <urn:c>";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 0))
        .with_axiom_operand_limit(NonZeroUsize::new(2).unwrap());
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
            error: ReadError::AxiomOperandLimit { limit: 2, .. },
            ..
        })
    ));
}
