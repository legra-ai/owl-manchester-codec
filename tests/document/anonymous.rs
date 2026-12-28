use std::{future::poll_fn, task::Poll};

use owl_manchester_codec::{DocumentEvent, ManchesterReader, ReadError, ReadFailure};
use tokio::io::{AsyncWriteExt, duplex};

use super::common::{class_limits, iri, limits, property_role};

#[tokio::test]
async fn preserves_scoped_anonymous_targets_across_annotation_positions() {
    use owl_structural_model::{
        Annotation, AnnotationSubject, AnnotationValue, Axiom, BlankNodeId,
    };

    let input = b"Ontology: Annotations: rdfs:seeAlso _:1.part\nClass: <urn:C> Annotations: rdfs:seeAlso _:1.part";
    let property = iri("http://www.w3.org/2000/01/rdf-schema#seeAlso");
    let mut observed = Vec::new();
    for scope in ["urn:document:a", "urn:document:b"] {
        let scope = iri(scope);
        let expected = BlankNodeId::try_new(scope.clone(), "1.part".to_owned()).unwrap();
        let mut reader = ManchesterReader::new(input.as_slice(), limits(128, 0))
            .with_class_expressions(class_limits(128, 8), Some(scope), property_role);
        reader.next_event().await.unwrap().unwrap();
        let Some(DocumentEvent::OntologyAnnotation(annotation)) =
            reader.next_event().await.unwrap()
        else {
            panic!("expected ontology annotation");
        };
        let value = AnnotationValue::AnonymousIndividual(expected);
        assert_eq!(
            *annotation,
            Annotation::new(property.clone(), value.clone())
        );
        reader.next_event().await.unwrap().unwrap();
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(Axiom::annotation_assertion(
                property.clone(),
                AnnotationSubject::Iri(iri("urn:C")),
                value,
            )))),
        );
        assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
        observed.push(annotation);
    }
    assert_ne!(observed[0], observed[1]);
}

#[tokio::test]
async fn anonymous_annotation_targets_require_valid_bounded_identity() {
    let no_scope = b"Ontology: Annotations: rdfs:seeAlso _:b";
    let mut reader = ManchesterReader::new(no_scope.as_slice(), limits(64, 0));
    reader.next_event().await.unwrap();
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure { error: ReadError::Unsupported { keyword, .. }, .. }) if keyword == "anonymous annotation value"
    ));

    let invalid = b"Ontology: Annotations: rdfs:seeAlso _:bad.";
    let mut reader =
        ManchesterReader::new(invalid.as_slice(), limits(64, 0)).with_blank_scope(iri("urn:scope"));
    reader.next_event().await.unwrap();
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::Syntax {
                expected: "anonymous individual label",
                ..
            },
            ..
        })
    ));

    let mut reader = ManchesterReader::new(no_scope.as_slice(), limits(64, 0))
        .with_blank_scope(iri(&format!("urn:{}", "x".repeat(64))));
    reader.next_event().await.unwrap();
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::TokenLimit { limit: 64, .. },
            ..
        })
    ));
}

#[tokio::test]
async fn fact_annotations_share_scope_without_enabling_class_expressions() {
    use owl_structural_model::{
        Annotation, AnnotationValue, Axiom, AxiomAnnotations, BlankNodeId, Individual,
        ObjectPropertyExpression,
    };
    let input =
        b"Ontology: Individual: <urn:i> Facts: Annotations: rdfs:seeAlso _:b <urn:p> <urn:j>";
    let scope = iri("urn:scope");
    let mut reader =
        ManchesterReader::new(input.as_slice(), limits(128, 0)).with_blank_scope(scope.clone());
    for _ in 0..2 {
        reader.next_event().await.unwrap().unwrap();
    }
    let axiom = Axiom::object_property_assertion(
        ObjectPropertyExpression::named(iri("urn:p")),
        Individual::named(iri("urn:i")),
        Individual::named(iri("urn:j")),
    )
    .with_annotations(AxiomAnnotations::new(vec![Annotation::new(
        iri("http://www.w3.org/2000/01/rdf-schema#seeAlso"),
        AnnotationValue::AnonymousIndividual(BlankNodeId::try_new(scope, "b".to_owned()).unwrap()),
    )]));
    assert_eq!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Axiom(Box::new(axiom)))
    );
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn streams_scoped_anonymous_fact_targets_before_next_operand() {
    use owl_structural_model::{
        Annotation, AnnotationValue, Axiom, AxiomAnnotations, BlankNodeId, Individual,
        ObjectPropertyExpression,
    };
    let (mut writer, input) = duplex(256);
    writer
        .write_all(
            b"Ontology: Individual: <urn:i> Facts: Annotations: rdfs:seeAlso _:b <urn:p> _:b,",
        )
        .await
        .unwrap();
    let scope = iri("urn:document");
    let mut reader = ManchesterReader::new(input, limits(128, 0)).with_blank_scope(scope.clone());
    let blank = BlankNodeId::try_new(scope, "b".to_owned()).unwrap();
    let subject = Individual::named(iri("urn:i"));
    let property = ObjectPropertyExpression::named(iri("urn:p"));
    for _ in 0..2 {
        reader.next_event().await.unwrap().unwrap();
    }
    let positive = Axiom::object_property_assertion(
        property.clone(),
        subject.clone(),
        Individual::anonymous(blank.clone()),
    )
    .with_annotations(AxiomAnnotations::new(vec![Annotation::new(
        iri("http://www.w3.org/2000/01/rdf-schema#seeAlso"),
        AnnotationValue::AnonymousIndividual(blank.clone()),
    )]));
    {
        let mut reading = std::pin::pin!(reader.next_event());
        poll_fn(|cx| {
            let Poll::Ready(result) = reading.as_mut().poll(cx) else {
                panic!("reader waited for the next fact after the delimiter");
            };
            assert_eq!(
                result.unwrap(),
                Some(DocumentEvent::Axiom(Box::new(positive.clone())))
            );
            Poll::Ready(())
        })
        .await;
    }
    writer.write_all(b"not <urn:p> _:b").await.unwrap();
    writer.shutdown().await.unwrap();
    let negative =
        Axiom::negative_object_property_assertion(property, subject, Individual::anonymous(blank));
    assert_eq!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Axiom(Box::new(negative)))
    );
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn resolves_anonymous_individual_relation_operands_in_document_scope() {
    use owl_structural_model::{Axiom, BlankNodeId, Individual};
    let input = b"Ontology: Individual: <urn:i> SameAs: _:b DifferentFrom: _:c SameIndividual: _:b, _:c DifferentIndividuals: _:b, <urn:i>";
    let scope = iri("urn:document");
    let mut reader =
        ManchesterReader::new(input.as_slice(), limits(128, 0)).with_blank_scope(scope.clone());
    let blank = |label: &str| {
        Individual::anonymous(BlankNodeId::try_new(scope.clone(), label.to_owned()).unwrap())
    };
    let named = Individual::named(iri("urn:i"));
    for _ in 0..2 {
        reader.next_event().await.unwrap().unwrap();
    }
    for axiom in [
        Axiom::same_individual(vec![named.clone(), blank("b")]).unwrap(),
        Axiom::different_individuals(vec![named.clone(), blank("c")]).unwrap(),
        Axiom::same_individual(vec![blank("b"), blank("c")]).unwrap(),
        Axiom::different_individuals(vec![blank("b"), named]).unwrap(),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(axiom)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn anonymous_frame_emits_axioms_without_a_declaration() {
    use owl_structural_model::{
        AnnotationSubject, AnnotationValue, Axiom, BlankNodeId, ClassExpression, Individual,
        ObjectPropertyExpression,
    };
    let input = b"Ontology:
        Individual: _:empty
        Individual: _:b
        Annotations: rdfs:seeAlso _:b
        Types: <urn:C>
        Facts: <urn:p> _:b
        SameAs: <urn:i>
        DifferentFrom: _:c";
    let scope = iri("urn:document");
    let mut reader =
        ManchesterReader::new(input.as_slice(), limits(128, 0)).with_blank_scope(scope.clone());
    let blank = BlankNodeId::try_new(scope.clone(), "b".to_owned()).unwrap();
    let subject = Individual::anonymous(blank.clone());
    assert!(matches!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Ontology(_))
    ));
    for axiom in [
        Axiom::annotation_assertion(
            iri("http://www.w3.org/2000/01/rdf-schema#seeAlso"),
            AnnotationSubject::AnonymousIndividual(blank.clone()),
            AnnotationValue::AnonymousIndividual(blank),
        ),
        Axiom::class_assertion(ClassExpression::named(iri("urn:C")), subject.clone()),
        Axiom::object_property_assertion(
            ObjectPropertyExpression::named(iri("urn:p")),
            subject.clone(),
            subject.clone(),
        ),
        Axiom::same_individual(vec![subject.clone(), Individual::named(iri("urn:i"))]).unwrap(),
        Axiom::different_individuals(vec![
            subject,
            Individual::anonymous(BlankNodeId::try_new(scope, "c".to_owned()).unwrap()),
        ])
        .unwrap(),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(axiom)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn anonymous_frame_streams_first_type_with_next_type_withheld() {
    use std::io::ErrorKind;

    let (mut source, input) = duplex(256);
    source
        .write_all(b"Ontology: Individual: _:b Types: <urn:C>,")
        .await
        .unwrap();
    let mut reader =
        ManchesterReader::new(input, limits(128, 0)).with_blank_scope(iri("urn:document"));
    assert!(matches!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Ontology(_))
    ));
    {
        let mut pending = std::pin::pin!(reader.next_event());
        poll_fn(|cx| {
            let Poll::Ready(result) = pending.as_mut().poll(cx) else {
                panic!("first anonymous frame axiom waited for the next type");
            };
            assert!(matches!(result.unwrap(), Some(DocumentEvent::Axiom(axiom))
                if matches!(axiom.as_ref(), owl_structural_model::Axiom::ClassAssertion { .. })));
            Poll::Ready(())
        })
        .await;
    }
    drop(reader);
    assert_eq!(
        source.write_all(b"<urn:D>").await.unwrap_err().kind(),
        ErrorKind::BrokenPipe
    );
}

#[tokio::test]
async fn empty_anonymous_frame_cannot_reopen_ontology_imports() {
    let input = b"Ontology: Individual: _:empty Import: <urn:late>";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(128, 0))
        .with_blank_scope(iri("urn:document"));
    assert!(matches!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Ontology(_))
    ));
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
