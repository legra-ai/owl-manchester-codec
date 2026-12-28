use owl_manchester_codec::{DocumentEvent, ManchesterReader, ReadError, ReadFailure};

use super::common::{class_limits, iri, limits, property_role};

#[tokio::test]
async fn streams_single_datatype_definition_and_keeps_frame_annotations() {
    use owl_structural_model::{AnnotationSubject, AnnotationValue, Axiom, DataRange, OwlLiteral};

    let input = b"Ontology:\nDatatype: <urn:Age>\nAnnotations: rdfs:label \"before\"\nEquivalentTo: integer\nAnnotations: rdfs:label \"after\"\nDatatype: <urn:Other>\nEquivalentTo: string";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(128, 0));
    reader.next_event().await.unwrap();
    reader.next_event().await.unwrap();
    for value in ["before", "after"] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(Axiom::annotation_assertion(
                iri("http://www.w3.org/2000/01/rdf-schema#label"),
                AnnotationSubject::Iri(iri("urn:Age")),
                AnnotationValue::Literal(OwlLiteral::string(value)),
            ))))
        );
        if value == "before" {
            assert_eq!(
                reader.next_event().await.unwrap(),
                Some(DocumentEvent::Axiom(Box::new(Axiom::datatype_definition(
                    iri("urn:Age"),
                    DataRange::datatype(iri("http://www.w3.org/2001/XMLSchema#integer")),
                ))))
            );
        }
    }
    reader.next_event().await.unwrap();
    assert_eq!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Axiom(Box::new(Axiom::datatype_definition(
            iri("urn:Other"),
            DataRange::datatype(iri("http://www.w3.org/2001/XMLSchema#string")),
        ))))
    );
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn datatype_definition_reuses_bounded_complex_data_range_parser() {
    use owl_structural_model::{Axiom, DataRange};

    let input =
        b"Ontology: Datatype: <urn:Age> EquivalentTo: integer and not decimal Class: <urn:Person>";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(128, 0))
        .with_class_expressions(class_limits(128, 8), None, property_role);
    reader.next_event().await.unwrap();
    reader.next_event().await.unwrap();
    let range = DataRange::data_intersection_of(vec![
        DataRange::datatype(iri("http://www.w3.org/2001/XMLSchema#integer")),
        DataRange::data_complement_of(DataRange::datatype(iri(
            "http://www.w3.org/2001/XMLSchema#decimal",
        ))),
    ])
    .unwrap();
    assert_eq!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Axiom(Box::new(Axiom::datatype_definition(
            iri("urn:Age"),
            range
        ))))
    );
    assert!(matches!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Axiom(_))
    ));
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn datatype_definition_refuses_multiple_ranges_and_duplicate_clauses() {
    let input = b"Ontology: Datatype: <urn:d> EquivalentTo: integer, decimal";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(128, 0));
    reader.next_event().await.unwrap();
    reader.next_event().await.unwrap();
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::Syntax {
                expected: "one data range for the datatype definition",
                ..
            },
            ..
        })
    ));

    let input = b"Ontology: Datatype: <urn:d> EquivalentTo: integer Annotations: rdfs:label \"x\" EquivalentTo: decimal";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(128, 0));
    for _ in 0..4 {
        reader.next_event().await.unwrap().unwrap();
    }
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::Syntax {
                expected: "at most one EquivalentTo: clause per datatype frame",
                ..
            },
            ..
        })
    ));
}

#[tokio::test]
async fn datatype_definition_refuses_unconfigured_complex_operands() {
    for operand in ["integer and decimal"] {
        let input = format!("Ontology: Datatype: <urn:d> EquivalentTo: {operand}");
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(128, 0));
        reader.next_event().await.unwrap();
        reader.next_event().await.unwrap();
        assert!(matches!(
            reader.next_event().await,
            Err(ReadFailure { error: ReadError::Unsupported { keyword, .. }, .. }) if keyword == "EquivalentTo:"
        ));
    }
}
