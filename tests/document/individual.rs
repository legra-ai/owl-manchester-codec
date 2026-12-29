use std::{future::poll_fn, num::NonZeroUsize, task::Poll};

use owl_manchester_codec::{DocumentEvent, ManchesterReader, ReadError, ReadFailure};
use tokio::io::{AsyncWriteExt, duplex};

use super::common::{class_limits, iri, limits, property_role};

#[tokio::test]
async fn streams_named_individual_types_and_identity_relations() {
    use owl_structural_model::{Axiom, ClassExpression, Entity, Individual};

    let input = b"Prefix: : <urn:ex:> Ontology:
        Individual: Alice Types: Person, :Agent
          SameAs: :A, <urn:B> DifferentFrom: :C, :D
        Individual: Bob Types: :Person";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 1));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Prefix { .. }))
    ));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    let al = Individual::named(iri("urn:ex:Alice"));
    let class = |name| ClassExpression::named(iri(name));
    let individual = |name| Individual::named(iri(name));
    for expected in [
        Axiom::declaration(Entity::named_individual(iri("urn:ex:Alice"))),
        Axiom::class_assertion(class("urn:ex:Person"), al.clone()),
        Axiom::class_assertion(class("urn:ex:Agent"), al.clone()),
        Axiom::same_individual(vec![al.clone(), individual("urn:ex:A")]).unwrap(),
        Axiom::same_individual(vec![al.clone(), individual("urn:B")]).unwrap(),
        Axiom::different_individuals(vec![al.clone(), individual("urn:ex:C")]).unwrap(),
        Axiom::different_individuals(vec![al, individual("urn:ex:D")]).unwrap(),
        Axiom::declaration(Entity::named_individual(iri("urn:ex:Bob"))),
        Axiom::class_assertion(class("urn:ex:Person"), individual("urn:ex:Bob")),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(expected)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn streams_complex_individual_type_before_the_next_operand_arrives() {
    use owl_structural_model::{Axiom, ClassExpression, Individual};

    let (mut writer, input) = duplex(256);
    writer
        .write_all(b"Ontology: Individual: <urn:i> Types: (<urn:A> or <urn:B>),")
        .await
        .unwrap();
    let mut reader = ManchesterReader::new(input, limits(64, 0)).with_class_expressions(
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
    {
        let mut event = std::pin::pin!(reader.next_event());
        poll_fn(|cx| {
            let Poll::Ready(result) = event.as_mut().poll(cx) else {
                panic!("reader waited for another type")
            };
            let class = ClassExpression::object_union_of(vec![
                ClassExpression::named(iri("urn:A")),
                ClassExpression::named(iri("urn:B")),
            ])
            .unwrap();
            assert_eq!(
                result.unwrap(),
                Some(DocumentEvent::Axiom(Box::new(Axiom::class_assertion(
                    class,
                    Individual::named(iri("urn:i"))
                ),)))
            );
            Poll::Ready(())
        })
        .await;
    }
    writer.shutdown().await.unwrap();
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::ClassExpression { .. },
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
async fn emits_whole_individual_axioms_and_closes_the_preceding_frame() {
    use owl_structural_model::{Axiom, Individual};

    let input = b"Ontology: Individual: <urn:i>
        SameIndividual: <urn:a>, <urn:b>, <urn:c>
        DifferentIndividuals: <urn:d>, <urn:e>
        Types: <urn:C>";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 0))
        .with_axiom_operand_limit(NonZeroUsize::new(3).unwrap());
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Axiom(_)))
    ));
    let named = |name| Individual::named(iri(name));
    for expected in [
        Axiom::same_individual(vec![named("urn:a"), named("urn:b"), named("urn:c")]).unwrap(),
        Axiom::different_individuals(vec![named("urn:d"), named("urn:e")]).unwrap(),
    ] {
        if matches!(&expected, Axiom::DifferentIndividuals { .. }) {
            // The next token is a frame-only clause, so its boundary cannot
            // complete the miscellaneous axiom.
            assert!(matches!(
                reader.next_event().await,
                Err(ReadFailure {
                    error: ReadError::Syntax { .. },
                    ..
                })
            ));
        } else {
            assert_eq!(
                reader.next_event().await.unwrap(),
                Some(DocumentEvent::Axiom(Box::new(expected)))
            );
        }
    }
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::Stopped,
            ..
        })
    ));

    let input = b"Ontology: DifferentIndividuals: <urn:d>, <urn:e>";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 0));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert_eq!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Axiom(Box::new(
            Axiom::different_individuals(vec![named("urn:d"), named("urn:e")]).unwrap(),
        )))
    );
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn validates_individual_list_shape_scope_and_budget() {
    let malformed = [
        ("Ontology: SameIndividual: <urn:a>", false),
        ("Ontology: DifferentIndividuals: <urn:a>,", false),
        ("Ontology: Individual: <urn:a> SameAs: \"literal\"", true),
    ];
    for (input, frame) in malformed {
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 0));
        assert!(matches!(
            reader.next_event().await,
            Ok(Some(DocumentEvent::Ontology(_)))
        ));
        if frame {
            assert!(matches!(
                reader.next_event().await,
                Ok(Some(DocumentEvent::Axiom(_)))
            ));
        }
        assert!(matches!(
            reader.next_event().await,
            Err(ReadFailure {
                error: ReadError::Syntax { .. },
                ..
            })
        ));
    }
    let input = b"Ontology: SameIndividual: <urn:a>, <urn:b>, <urn:c>";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 0))
        .with_axiom_operand_limit(NonZeroUsize::new(2).unwrap());
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::AxiomOperandLimit { limit: 2, .. },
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
    for input in ["Ontology: SameIndividual: <urn:a>, _:b"] {
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 0));
        assert!(matches!(
            reader.next_event().await,
            Ok(Some(DocumentEvent::Ontology(_)))
        ));
        if input.contains("Individual: <urn:a> DifferentFrom:") {
            assert!(matches!(
                reader.next_event().await,
                Ok(Some(DocumentEvent::Axiom(_)))
            ));
        }
        assert!(matches!(
            reader.next_event().await,
            Err(ReadFailure {
                error: ReadError::Unsupported { .. },
                ..
            })
        ));
    }
}

#[tokio::test]
async fn streams_positive_and_negative_individual_facts() {
    use owl_structural_model::{Axiom, Individual, ObjectPropertyExpression, OwlLiteral};

    let text = b"Prefix: : <urn:ex:> Ontology: Individual: :i
        Facts: :knows :j, not :knows :k, :age 33, not :name \"x\"^^xsd:string";
    let mut reader = ManchesterReader::new(text.as_slice(), limits(64, 1));
    for _ in 0..3 {
        reader.next_event().await.unwrap().unwrap();
    }
    let subject = Individual::named(iri("urn:ex:i"));
    let property = ObjectPropertyExpression::named(iri("urn:ex:knows"));
    let age = OwlLiteral::typed(
        "33".to_owned(),
        iri("http://www.w3.org/2001/XMLSchema#integer"),
    )
    .unwrap();
    for axiom in [
        Axiom::object_property_assertion(
            property.clone(),
            subject.clone(),
            Individual::named(iri("urn:ex:j")),
        ),
        Axiom::negative_object_property_assertion(
            property,
            subject.clone(),
            Individual::named(iri("urn:ex:k")),
        ),
        Axiom::data_property_assertion(iri("urn:ex:age"), subject.clone(), age),
        Axiom::negative_data_property_assertion(
            iri("urn:ex:name"),
            subject,
            OwlLiteral::string("x".to_owned()),
        ),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(axiom)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn yields_a_fact_before_the_next_operand_and_stops_on_later_error() {
    let (mut writer, input) = duplex(256);
    writer
        .write_all(b"Ontology: Individual: <urn:i> Facts: Annotations: rdfs:label \"meta\" <urn:p> \"hello\"@en,")
        .await
        .unwrap();
    let mut reader = ManchesterReader::new(input, limits(64, 0));
    for _ in 0..2 {
        reader.next_event().await.unwrap().unwrap();
    }
    {
        let mut event = std::pin::pin!(reader.next_event());
        poll_fn(|cx| {
            let Poll::Ready(result) = event.as_mut().poll(cx) else {
                panic!("reader waited for the next fact");
            };
            assert!(matches!(result, Ok(Some(DocumentEvent::Axiom(_)))));
            Poll::Ready(())
        })
        .await;
    }
    writer.write_all(b"not <urn:p>").await.unwrap();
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
async fn refuses_unsupported_or_malformed_facts_before_emission() {
    for fact in [
        "Annotations: Annotations: rdfs:label \"x\" <urn:p> <urn:i>",
        "<urn:p> _:b",
        "<urn:p> \"oversized\"@not_a_language",
        "inverse <urn:p> <urn:i>",
        "not not <urn:i>",
        "<urn:p> <urn:i> <urn:j>",
        "<urn:p> \"x\"^^ xsd:string",
    ] {
        let input = format!("Ontology: Individual: <urn:i> Facts: {fact}");
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 0));
        for _ in 0..2 {
            reader.next_event().await.unwrap().unwrap();
        }
        let error = reader.next_event().await.unwrap_err();
        if fact.ends_with("_:b") {
            assert!(
                matches!(error.error, ReadError::Unsupported { .. }),
                "{fact}: {error}"
            );
        } else {
            assert!(
                matches!(
                    error.error,
                    ReadError::Syntax { .. } | ReadError::KeywordAsName { .. }
                ),
                "{fact}: {error}"
            );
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

#[tokio::test]
async fn manchester_facts_attach_annotations_to_each_axiom() {
    use owl_structural_model::{
        Annotation, AnnotationValue, Axiom, AxiomAnnotations, Individual, ObjectPropertyExpression,
        OwlLiteral,
    };

    let text = br#"Ontology: Individual: <urn:i>
        Facts: Annotations: rdfs:label "first"@en, rdfs:seeAlso <urn:source>
               <urn:knows> <urn:j>,
               Annotations: rdfs:label "second" not <urn:name> "x",
               <urn:knows> <urn:k>"#;
    let mut reader = ManchesterReader::new(text.as_slice(), limits(128, 0))
        .with_axiom_operand_limit(NonZeroUsize::new(2).unwrap());
    for _ in 0..2 {
        reader.next_event().await.unwrap().unwrap();
    }
    let subject = Individual::named(iri("urn:i"));
    let property = ObjectPropertyExpression::named(iri("urn:knows"));
    let expected = [
        Axiom::object_property_assertion(
            property.clone(),
            subject.clone(),
            Individual::named(iri("urn:j")),
        )
        .with_annotations(AxiomAnnotations::new(vec![
            Annotation::new(
                iri("http://www.w3.org/2000/01/rdf-schema#label"),
                AnnotationValue::Literal(OwlLiteral::language_tagged(
                    "first",
                    rdf_structural_model::LanguageTag::try_new("en".to_owned()).unwrap(),
                )),
            ),
            Annotation::new(
                iri("http://www.w3.org/2000/01/rdf-schema#seeAlso"),
                AnnotationValue::Iri(iri("urn:source")),
            ),
        ])),
        Axiom::negative_data_property_assertion(
            iri("urn:name"),
            subject.clone(),
            OwlLiteral::string("x"),
        )
        .with_annotations(AxiomAnnotations::new(vec![Annotation::new(
            iri("http://www.w3.org/2000/01/rdf-schema#label"),
            AnnotationValue::Literal(OwlLiteral::string("second")),
        )])),
        Axiom::object_property_assertion(property, subject, Individual::named(iri("urn:k"))),
    ];
    for axiom in expected {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(axiom)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn fact_annotation_limit_stops_before_reading_the_next_annotation() {
    let (mut sender, input) = duplex(256);
    sender
        .write_all(br#"Ontology: Individual: <urn:i> Facts: Annotations: rdfs:label "first","#)
        .await
        .unwrap();
    let mut reader = ManchesterReader::new(input, limits(128, 0))
        .with_axiom_operand_limit(NonZeroUsize::new(1).unwrap());
    for _ in 0..2 {
        reader.next_event().await.unwrap().unwrap();
    }
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::AxiomOperandLimit { limit: 1, .. },
            ..
        })
    ));
}
