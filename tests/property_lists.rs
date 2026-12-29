use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_manchester_codec::{
    DocumentEvent, DocumentLimits, Limits, ManchesterReader, NameRole, ReadError, ReadFailure,
};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, ObjectPropertyExpression, OwlLiteral,
};

fn iri(text: &str) -> Iri<String> {
    Iri::parse_owned(text.to_owned()).unwrap()
}

fn property_role(property: &Iri<String>, role: NameRole) -> bool {
    let local = property.as_str();
    match role {
        NameRole::ObjectProperty => local.starts_with("urn:o") || local == "urn:both",
        NameRole::DataProperty => local.starts_with("urn:d") || local == "urn:both",
        _ => false,
    }
}

fn reader(input: &str, resolver: bool, operands: usize) -> ManchesterReader<&[u8]> {
    let limits = DocumentLimits {
        token_bytes: NonZeroUsize::new(128).unwrap(),
        prefixes: 0,
    };
    let reader = ManchesterReader::new(input.as_bytes(), limits)
        .with_axiom_operand_limit(NonZeroUsize::new(operands).unwrap());
    if !resolver {
        return reader;
    }
    let class_limits = Limits {
        input_bytes: NonZeroUsize::new(256).unwrap(),
        iri_bytes: NonZeroUsize::new(128).unwrap(),
        depth: 8,
    };
    reader.with_class_expressions(class_limits, None, property_role)
}

fn label(text: &str) -> AxiomAnnotations {
    AxiomAnnotations::new(vec![Annotation::new(
        iri("http://www.w3.org/2000/01/rdf-schema#label"),
        AnnotationValue::Literal(OwlLiteral::string(text.to_owned())),
    )])
}

fn object(text: &str) -> ObjectPropertyExpression {
    ObjectPropertyExpression::named(iri(text))
}

#[tokio::test]
async fn streams_annotated_object_and_data_property_lists() {
    let input = r#"Ontology:
        EquivalentProperties: Annotations: rdfs:label "eq" <urn:o1>, inverse <urn:o2>
        DisjointProperties: <urn:o1>, <urn:o2>, <urn:o3>
        EquivalentProperties: <urn:d1>, <urn:d2>
        DisjointProperties: Annotations: rdfs:label "dis" <urn:d1>, <urn:d2>
        Class: <urn:C>"#;
    let mut reader = reader(input, true, 256);
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    let expected = [
        Axiom::equivalent_object_properties(vec![
            object("urn:o1"),
            ObjectPropertyExpression::inverse_of(iri("urn:o2")),
        ])
        .unwrap()
        .with_annotations(label("eq")),
        Axiom::disjoint_object_properties(vec![
            object("urn:o1"),
            object("urn:o2"),
            object("urn:o3"),
        ])
        .unwrap(),
        Axiom::equivalent_data_properties(vec![iri("urn:d1"), iri("urn:d2")]).unwrap(),
        Axiom::disjoint_data_properties(vec![iri("urn:d1"), iri("urn:d2")])
            .unwrap()
            .with_annotations(label("dis")),
    ];
    for axiom in expected {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(axiom)))
        );
    }
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Axiom(_)))
    ));
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

async fn first_error(input: &str, resolver: bool, operands: usize) -> ReadFailure {
    let mut reader = reader(input, resolver, operands);
    loop {
        match reader.next_event().await {
            Ok(Some(DocumentEvent::End)) => panic!("accepted {input}"),
            Ok(_) => {}
            Err(error) => return error,
        }
    }
}

#[tokio::test]
async fn refuses_unresolved_mixed_short_or_oversized_property_lists() {
    let unsupported = first_error(
        "Ontology: EquivalentProperties: <urn:o1>, <urn:o2>",
        false,
        8,
    )
    .await;
    assert!(
        matches!(&unsupported.error, ReadError::Unsupported { keyword, .. } if keyword == "EquivalentProperties:")
    );
    for (input, check) in [
        (
            "Ontology: DisjointProperties: <urn:o1>, <urn:d1>",
            (|error: &ReadError| matches!(error, ReadError::Syntax { offset: 40, .. }))
                as fn(&ReadError) -> bool,
        ),
        ("Ontology: EquivalentProperties: <urn:o1>", |error| {
            matches!(error, ReadError::Syntax { .. })
        }),
        (
            "Ontology: EquivalentProperties: <urn:both>, <urn:o1>",
            |error| matches!(error, ReadError::AmbiguousPropertyRole { offset: 32, .. }),
        ),
        (
            "Ontology: EquivalentProperties: <urn:x>, <urn:o1>",
            |error| matches!(error, ReadError::UnresolvedPropertyRole { .. }),
        ),
        (
            "Ontology: EquivalentProperties: inverse <urn:d1>, <urn:o1>",
            |error| matches!(error, ReadError::UnresolvedPropertyRole { .. }),
        ),
        (
            r#"Ontology: EquivalentProperties: <urn:o1>, Annotations: rdfs:label "x" <urn:o2>"#,
            |error| matches!(error, ReadError::Syntax { .. }),
        ),
    ] {
        let error = first_error(input, true, 8).await;
        assert!(check(&error.error), "{input}: {error:?}");
    }
    let error = first_error(
        "Ontology: DisjointProperties: <urn:o1>, <urn:o2>, <urn:o3>",
        true,
        2,
    )
    .await;
    assert!(matches!(
        error.error,
        ReadError::AxiomOperandLimit { limit: 2, .. }
    ));
}
