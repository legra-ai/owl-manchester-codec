use std::{future::poll_fn, num::NonZeroUsize, task::Poll};

use owl_manchester_codec::{DocumentEvent, ManchesterReader, ReadError, ReadFailure};
use tokio::io::{AsyncWriteExt, duplex};

use super::common::{iri, limits};

#[tokio::test]
async fn nested_ontology_annotation_matches_manchester_quick_reference() {
    use owl_structural_model::{Annotation, AnnotationValue, AxiomAnnotations, OwlLiteral};

    // Dated OWL 2 Manchester Syntax Note, §3 (Quick Reference).
    let input = br#"Prefix: : <http://ex.com/owl/families#>
Ontology:
Annotations: creator John,
             Annotations: rdfs:comment "Creation Year"
               creationYear 2008,
             mainClass Person"#;
    let mut reader = ManchesterReader::new(input.as_slice(), limits(128, 1));
    reader.next_event().await.unwrap().unwrap();
    reader.next_event().await.unwrap().unwrap();
    let root = "http://ex.com/owl/families#";
    let expected = [
        Annotation::new(
            iri(&format!("{root}creator")),
            AnnotationValue::Iri(iri(&format!("{root}John"))),
        ),
        Annotation::new(
            iri(&format!("{root}creationYear")),
            AnnotationValue::Literal(
                OwlLiteral::typed("2008", iri("http://www.w3.org/2001/XMLSchema#integer")).unwrap(),
            ),
        )
        .with_annotations(AxiomAnnotations::new(vec![Annotation::new(
            iri("http://www.w3.org/2000/01/rdf-schema#comment"),
            AnnotationValue::Literal(OwlLiteral::string("Creation Year")),
        )])),
        Annotation::new(
            iri(&format!("{root}mainClass")),
            AnnotationValue::Iri(iri(&format!("{root}Person"))),
        ),
    ];
    for annotation in expected {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::OntologyAnnotation(Box::new(annotation)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn nested_frame_annotation_streams_with_next_operand_withheld() {
    use owl_structural_model::{
        Annotation, AnnotationSubject, AnnotationValue, Axiom, AxiomAnnotations,
    };

    let (mut source, input) = duplex(256);
    source.write_all(b"Ontology: Class: <urn:C> Annotations: Annotations: Annotations: <urn:deep> <urn:v> <urn:inner> <urn:v>, <urn:sibling> <urn:v> <urn:root> <urn:v>,").await.unwrap();
    let mut reader = ManchesterReader::new(input, limits(128, 0));
    reader.next_event().await.unwrap().unwrap();
    reader.next_event().await.unwrap().unwrap();
    let value = AnnotationValue::Iri(iri("urn:v"));
    let first = Annotation::new(iri("urn:inner"), value.clone()).with_annotations(
        AxiomAnnotations::new(vec![Annotation::new(iri("urn:deep"), value.clone())]),
    );
    let sibling = Annotation::new(iri("urn:sibling"), value.clone());
    let axiom =
        Axiom::annotation_assertion(iri("urn:root"), AnnotationSubject::Iri(iri("urn:C")), value)
            .with_annotations(AxiomAnnotations::new(vec![first, sibling]));
    {
        let mut event = std::pin::pin!(reader.next_event());
        poll_fn(|cx| {
            let Poll::Ready(result) = event.as_mut().poll(cx) else {
                panic!("reader waited for another frame annotation");
            };
            assert_eq!(
                result.unwrap(),
                Some(DocumentEvent::Axiom(Box::new(axiom.clone())))
            );
            Poll::Ready(())
        })
        .await;
    }
    drop(reader);
    assert_eq!(
        source
            .write_all(b"<urn:next> <urn:value>")
            .await
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::BrokenPipe
    );
}

#[tokio::test]
async fn nested_fact_annotations_share_one_node_budget() {
    let input = b"Ontology: Individual: <urn:i> Facts: Annotations: Annotations: <urn:inner> <urn:v> <urn:outer> <urn:v>, <urn:sibling> <urn:v> <urn:p> <urn:j>";
    for limit in [2, 3] {
        let mut reader = ManchesterReader::new(input.as_slice(), limits(128, 0))
            .with_axiom_operand_limit(NonZeroUsize::new(limit).unwrap());
        reader.next_event().await.unwrap().unwrap();
        reader.next_event().await.unwrap().unwrap();
        let actual = reader.next_event().await;
        if limit == 2 {
            assert!(matches!(
                actual,
                Err(ReadFailure {
                    error: ReadError::AxiomOperandLimit { limit: 2, .. },
                    ..
                })
            ));
        } else {
            let Some(DocumentEvent::Axiom(axiom)) = actual.unwrap() else {
                panic!("expected fully annotated axiom");
            };
            let annotations = axiom.annotations().as_slice();
            assert_eq!(annotations.len(), 2);
            assert_eq!(annotations[0].property(), &iri("urn:outer"));
            assert_eq!(
                annotations[0].annotations().as_slice()[0].property(),
                &iri("urn:inner")
            );
            assert_eq!(annotations[1].property(), &iri("urn:sibling"));
            assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
        }
    }
}

#[tokio::test]
async fn annotation_depth_is_bounded_independently_of_node_budget() {
    for depth in [64, 65] {
        let input = format!(
            "Ontology: {}{}",
            "Annotations: ".repeat(depth),
            "<urn:p> <urn:v> ".repeat(depth)
        );
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(128, 0));
        reader.next_event().await.unwrap().unwrap();
        let actual = reader.next_event().await;
        if depth == 64 {
            let Some(DocumentEvent::OntologyAnnotation(annotation)) = actual.unwrap() else {
                panic!("expected nested ontology annotation");
            };
            let mut child = annotation.as_ref();
            for _ in 1..depth {
                child = &child.annotations().as_slice()[0];
            }
            assert!(child.annotations().is_empty());
        } else {
            assert!(matches!(
                actual,
                Err(ReadFailure {
                    error: ReadError::AnnotationDepthLimit { limit: 64, .. },
                    ..
                })
            ));
        }
    }
}

#[tokio::test]
async fn exhausted_nested_list_budget_refuses_before_reading_another_item() {
    let (mut source, input) = duplex(128);
    source
        .write_all(b"Ontology: Annotations: Annotations: <urn:child> <urn:v>,")
        .await
        .unwrap();
    let mut reader = ManchesterReader::new(input, limits(128, 0))
        .with_axiom_operand_limit(NonZeroUsize::new(2).unwrap());
    reader.next_event().await.unwrap().unwrap();
    let mut call = std::pin::pin!(reader.next_event());
    poll_fn(|cx| {
        assert!(matches!(
            call.as_mut().poll(cx),
            Poll::Ready(Err(ReadFailure {
                error: ReadError::AxiomOperandLimit { limit: 2, .. },
                ..
            }))
        ));
        Poll::Ready(())
    })
    .await;
}
