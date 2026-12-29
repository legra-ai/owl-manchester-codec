use std::{future::poll_fn, task::Poll};

use owl_manchester_codec::{DocumentEvent, ManchesterReader, ReadError, ReadFailure};
use tokio::io::{AsyncWriteExt, duplex};

use super::common::{iri, limits};

#[tokio::test]
async fn streams_ontology_annotations_with_iris_and_each_literal_kind() {
    use owl_structural_model::{Annotation, AnnotationValue, OwlDatatype, OwlLiteral};
    use rdf_structural_model::LanguageTag;

    let input = r##"Prefix: : <urn:ex:> Ontology: Import: <urn:dep>
        Annotations: :link :Target, rdfs:label "a\"#x\\z"@en-GB,
          :plain "hello", :count +001, :decimal -2.50, :float .5E+1f,
          :typed "opaque"^^<urn:datatype>
        Annotations: :builtin "007"^^integer
        Class: :SomeClass"##;
    let mut reader = ManchesterReader::new(input.as_bytes(), limits(96, 1));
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
        Some(DocumentEvent::Import(iri("urn:dep")))
    );
    let literal = AnnotationValue::Literal;
    let typed = |lexical, datatype: OwlDatatype| {
        literal(OwlLiteral::typed(lexical, iri(datatype.as_str())).unwrap())
    };
    for (property, value) in [
        ("urn:ex:link", AnnotationValue::Iri(iri("urn:ex:Target"))),
        (
            "http://www.w3.org/2000/01/rdf-schema#label",
            literal(OwlLiteral::language_tagged(
                "a\"#x\\z",
                LanguageTag::try_new("en-GB".to_owned()).unwrap(),
            )),
        ),
        ("urn:ex:plain", literal(OwlLiteral::string("hello"))),
        ("urn:ex:count", typed("+001", OwlDatatype::Integer)),
        ("urn:ex:decimal", typed("-2.50", OwlDatatype::Decimal)),
        ("urn:ex:float", typed(".5E+1", OwlDatatype::Float)),
        (
            "urn:ex:typed",
            literal(OwlLiteral::typed("opaque", iri("urn:datatype")).unwrap()),
        ),
        ("urn:ex:builtin", typed("007", OwlDatatype::Integer)),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::OntologyAnnotation(Box::new(
                Annotation::new(iri(property), value)
            )))
        );
    }
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Axiom(_)))
    ));
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn delivers_one_annotation_before_reading_the_next_item() {
    use owl_structural_model::{Annotation, AnnotationValue, OwlLiteral};

    let (mut writer, input) = duplex(256);
    writer
        .write_all(b"Ontology: Annotations: <urn:label> \"ok\",")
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
                panic!("reader waited for a later annotation");
            };
            assert_eq!(
                result.unwrap(),
                Some(DocumentEvent::OntologyAnnotation(Box::new(
                    Annotation::new(
                        iri("urn:label"),
                        AnnotationValue::Literal(OwlLiteral::string("ok"))
                    )
                )))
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
async fn refuses_bad_annotation_suffixes_and_late_imports() {
    for input in [
        "Ontology: Annotations:",
        "Ontology: Annotations: <urn:p>",
        "Ontology: Annotations: Annotations: <urn:meta> <urn:target> <urn:p>",
        "Ontology: Annotations: <urn:p> \"a\" @en",
        "Ontology: Annotations: <urn:p> \"a\"^^ <urn:t>",
        "Ontology: Annotations: <urn:p> \"a\"@en--rtl",
        "Ontology: Annotations: <urn:p> \"a\"^^rdf:langString",
        "Ontology: Annotations: <urn:p> \"a\\n\"",
        "Ontology: Annotations: <urn:p> \"a\" Import: <urn:late>",
    ] {
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 0));
        assert!(matches!(
            reader.next_event().await,
            Ok(Some(DocumentEvent::Ontology(_)))
        ));
        assert!(
            matches!(
                reader.next_event().await,
                Err(ReadFailure {
                    error: ReadError::Syntax { .. } | ReadError::StringEscape { .. },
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
    {
        let input = "Ontology: Annotations: <urn:p> _:a";
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 0));
        assert!(matches!(
            reader.next_event().await,
            Ok(Some(DocumentEvent::Ontology(_)))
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
    }
}

#[tokio::test]
async fn bounds_annotation_payload_and_implicit_datatype_expansion() {
    let mut reader = ManchesterReader::new(
        br#"Ontology: Annotations: <urn:p> "\\x\\y\\z\\a\\b""#.as_slice(),
        limits(12, 0),
    );
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::TokenLimit { limit: 12, .. },
            ..
        })
    ));

    let mut reader = ManchesterReader::new(
        b"Ontology: Annotations: <urn:p> 1".as_slice(),
        limits(20, 0),
    );
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::TokenLimit { limit: 20, .. },
            ..
        })
    ));
}

#[tokio::test]
async fn maps_named_frame_annotations_to_assertions_and_preserves_context() {
    use owl_structural_model::{
        Annotation, AnnotationSubject, AnnotationValue, Axiom, ClassExpression, Entity, OwlLiteral,
    };

    let input = br#"Ontology: Annotations: <urn:title> "ontology"
        Class: <urn:Person> Annotations: <urn:title> "person", <urn:link> <urn:target>
        SubClassOf: <urn:Agent> Individual: <urn:Alice> Annotations: <urn:title> "individual""#;
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 0));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert_eq!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::OntologyAnnotation(Box::new(
            Annotation::new(
                iri("urn:title"),
                AnnotationValue::Literal(OwlLiteral::string("ontology"))
            ),
        )))
    );
    let literal = |text| AnnotationValue::Literal(OwlLiteral::string(text));
    let assertion =
        |p, s, value| Axiom::annotation_assertion(iri(p), AnnotationSubject::Iri(iri(s)), value);
    for expected in [
        Axiom::declaration(Entity::class(iri("urn:Person"))),
        assertion("urn:title", "urn:Person", literal("person")),
        assertion(
            "urn:link",
            "urn:Person",
            AnnotationValue::Iri(iri("urn:target")),
        ),
        Axiom::sub_class_of(
            ClassExpression::named(iri("urn:Person")),
            ClassExpression::named(iri("urn:Agent")),
        ),
        Axiom::declaration(Entity::named_individual(iri("urn:Alice"))),
        assertion("urn:title", "urn:Alice", literal("individual")),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(expected)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn maps_each_annotation_property_clause_item_to_its_structural_axiom() {
    use owl_structural_model::{Axiom, Entity, OwlDatatype};

    let input = b"Ontology: AnnotationProperty: <urn:p> Domain: <urn:a>, <urn:b>
        Range: xsd:string SubPropertyOf: <urn:q>, <urn:r>";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 0));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    let p = iri("urn:p");
    for expected in [
        Axiom::declaration(Entity::annotation_property(p.clone())),
        Axiom::annotation_property_domain(p.clone(), iri("urn:a")),
        Axiom::annotation_property_domain(p.clone(), iri("urn:b")),
        Axiom::annotation_property_range(p.clone(), iri(OwlDatatype::String.as_str())),
        Axiom::sub_annotation_property_of(p.clone(), iri("urn:q")),
        Axiom::sub_annotation_property_of(p, iri("urn:r")),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(expected)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn streams_frame_annotations_and_refuses_unsupported_or_malformed_lists() {
    let (mut writer, input) = duplex(256);
    writer
        .write_all(b"Ontology: Class: <urn:C> Annotations: <urn:p> \"one\",")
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
            assert!(matches!(
                call.as_mut().poll(cx),
                Poll::Ready(Ok(Some(DocumentEvent::Axiom(_))))
            ));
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

    for input in ["Ontology: Class: <urn:p> HasKey: <urn:q>"] {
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

    let mut reader = ManchesterReader::new(
        b"Ontology: AnnotationProperty: <urn:p> Range: \"text\"".as_slice(),
        limits(64, 0),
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
            error: ReadError::Syntax { .. },
            ..
        })
    ));
}
