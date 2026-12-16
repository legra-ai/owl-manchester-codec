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
        b"Ontology: EquivalentProperties: <urn:C>, <urn:D>".as_slice(),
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
    writer.write_all(b" HasKey: <urn:key>").await.unwrap();
    assert!(
        matches!(reader.next_event().await, Err(ReadError::Unsupported { keyword, .. }) if keyword == "HasKey:")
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
        Err(ReadError::Syntax { .. })
    ));
    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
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
            matches!(reader.next_event().await, Err(ReadError::Syntax { .. })),
            "{input}"
        );
        assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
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
                Err(ReadError::Unsupported { .. })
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
        Err(ReadError::TokenLimit { limit: 12, .. })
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
        Err(ReadError::TokenLimit { limit: 20, .. })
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
        Err(ReadError::Syntax { .. })
    ));

    for input in [
        "Ontology: AnnotationProperty: <urn:p> Domain: Annotations: <urn:meta> <urn:v> <urn:C>",
        "Ontology: Class: <urn:p> HasKey: <urn:q>",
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
        Err(ReadError::Syntax { .. })
    ));
}

fn class_limits(bytes: usize, depth: usize) -> owl_manchester_codec::Limits {
    owl_manchester_codec::Limits {
        input_bytes: NonZeroUsize::new(bytes).unwrap(),
        iri_bytes: NonZeroUsize::new(128).unwrap(),
        depth,
    }
}

fn property_role(property: &Iri<String>, role: owl_manchester_codec::NameRole) -> bool {
    use owl_manchester_codec::NameRole::*;
    matches!(
        (property.as_str(), role),
        ("urn:ex:knows", ObjectProperty) | ("urn:ex:age", DataProperty)
    )
}

#[tokio::test]
async fn complex_class_items_share_editor_semantics_and_preserve_nested_delimiters() {
    use owl_manchester_codec::{Name, NameRole, parse_class_expression_with_scope};
    use owl_structural_model::{Axiom, ClassExpression, Entity};

    let source = r##"Prefix: : <urn:ex:> Ontology: Class: C
        SubClassOf: knows some (not (:A or <urn:ex:fragment#B>)), # skip comma, Class:
            :age only (integer[>=4, <9] or {1, 2}),
            :age only integer[>= "4"^^<http://www.w3.org/2001/XMLSchema#integer>]
        EquivalentTo: :age value ",Annotations:"^^<urn:datatype>
        DisjointWith: {:a, _:b} Class: D"##;
    let scope = iri("urn:document");
    let mut reader = ManchesterReader::new(source.as_bytes(), limits(96, 1))
        .with_class_expressions(class_limits(512, 16), Some(scope.clone()), property_role);
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Prefix { .. }))
    ));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    let c = ClassExpression::named(iri("urn:ex:C"));
    let expected = |input| {
        parse_class_expression_with_scope(input, class_limits(512, 16), &scope, |name, role| {
            let name = match name {
                Name::Full(iri) => iri.as_str().to_owned(),
                Name::Short(text) => format!("urn:ex:{}", text.strip_prefix(':').unwrap_or(text)),
            };
            let expanded = iri(&name);
            if matches!(role, NameRole::DataProperty | NameRole::ObjectProperty)
                && !property_role(&expanded, role)
            {
                None
            } else {
                Some(expanded)
            }
        })
        .unwrap()
    };
    for axiom in [
        Axiom::declaration(Entity::class(iri("urn:ex:C"))),
        Axiom::sub_class_of(
            c.clone(),
            expected("knows some (not (:A or <urn:ex:fragment#B>))"),
        ),
        Axiom::sub_class_of(
            c.clone(),
            expected(":age only (integer[>=4, <9] or {1, 2})"),
        ),
        Axiom::sub_class_of(
            c.clone(),
            expected(":age only integer[>= \"4\"^^<http://www.w3.org/2001/XMLSchema#integer>]"),
        ),
        Axiom::equivalent_classes(vec![
            c.clone(),
            expected(":age value \",Annotations:\"^^<urn:datatype>"),
        ])
        .unwrap(),
        Axiom::disjoint_classes(vec![c, expected("{:a, _:b}")]).unwrap(),
        Axiom::declaration(Entity::class(iri("urn:ex:D"))),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(axiom)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn bounds_one_complex_operand_without_waiting_for_a_later_item() {
    let (mut writer, input) = duplex(512);
    writer
        .write_all(b"Ontology: Class: <urn:C> SubClassOf: not (<urn:B> or <urn:A>),")
        .await
        .unwrap();
    let mut reader = ManchesterReader::new(input, limits(64, 0)).with_class_expressions(
        class_limits(128, 4),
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
    writer.write_all(b" <urn:A> and <urn:B>").await.unwrap();
    writer.shutdown().await.unwrap();
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Axiom(_)))
    ));
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn refuses_malformed_complex_operands_and_exposes_the_exact_source_span() {
    use owl_manchester_codec::ParseError;

    let input = "Ontology: Class: <urn:C> SubClassOf: <urn:p> some <urn:A>";
    let start = input.find(" <urn:p>").unwrap();
    let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 0)).with_class_expressions(
        class_limits(128, 4),
        None,
        |_, _| false,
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
        Err(ReadError::ClassExpression { offset, error: ParseError::UnresolvedProperty { offset: 1 } }) if offset == start
    ));
    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));

    for (bytes, depth, tail) in [
        (12, 8, "not (<urn:A> or <urn:B>)"),
        (128, 1, "not (<urn:A> or <urn:B>)"),
        (128, 8, "not (<urn:A>, <urn:B>]"),
        (128, 8, "not (<urn:A> or <urn:B>"),
    ] {
        let input = format!("Ontology: Class: <urn:C> SubClassOf: {tail}");
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 0))
            .with_class_expressions(class_limits(bytes, depth), None, property_role);
        assert!(matches!(
            reader.next_event().await,
            Ok(Some(DocumentEvent::Ontology(_)))
        ));
        assert!(matches!(
            reader.next_event().await,
            Ok(Some(DocumentEvent::Axiom(_)))
        ));
        assert!(reader.next_event().await.is_err(), "{tail}");
        assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
    }
}

#[tokio::test]
async fn maps_whole_class_lists_to_single_ordered_document_events() {
    use owl_structural_model::{Axiom, ClassExpression, Entity};

    let input = b"Ontology: Class: <urn:C> DisjointUnionOf: <urn:A>, <urn:B>, <urn:D>
        SubClassOf: <urn:Parent> EquivalentClasses: <urn:E>, <urn:F>, <urn:G>
        DisjointClasses: <urn:H>, <urn:I> Class: <urn:J>";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 0));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    let class = |name| ClassExpression::named(iri(name));
    for expected in [
        Axiom::declaration(Entity::class(iri("urn:C"))),
        Axiom::disjoint_union(
            iri("urn:C"),
            vec![class("urn:A"), class("urn:B"), class("urn:D")],
        )
        .unwrap(),
        Axiom::sub_class_of(class("urn:C"), class("urn:Parent")),
        Axiom::equivalent_classes(vec![class("urn:E"), class("urn:F"), class("urn:G")]).unwrap(),
        Axiom::disjoint_classes(vec![class("urn:H"), class("urn:I")]).unwrap(),
        Axiom::declaration(Entity::class(iri("urn:J"))),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Axiom(Box::new(expected)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn whole_class_lists_support_complex_operands_and_wait_for_the_complete_axiom() {
    use owl_structural_model::{Axiom, ClassExpression, Entity};

    let (mut writer, source) = duplex(256);
    writer
        .write_all(b"Ontology: Class: <urn:C> DisjointUnionOf: (<urn:A> or <urn:B>),")
        .await
        .unwrap();
    let mut reader = ManchesterReader::new(source, limits(64, 0)).with_class_expressions(
        class_limits(128, 4),
        None,
        property_role,
    );
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert_eq!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Axiom(Box::new(Axiom::declaration(
            Entity::class(iri("urn:C"))
        ))))
    );
    let mut event = std::pin::pin!(reader.next_event());
    poll_fn(|cx| {
        assert!(event.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    writer
        .write_all(b" not <urn:D> Class: <urn:E>")
        .await
        .unwrap();
    let class = |name| ClassExpression::named(iri(name));
    let expected = Axiom::disjoint_union(
        iri("urn:C"),
        vec![
            ClassExpression::object_union_of(vec![class("urn:A"), class("urn:B")]).unwrap(),
            ClassExpression::object_complement_of(class("urn:D")),
        ],
    )
    .unwrap();
    assert_eq!(
        event.await.unwrap(),
        Some(DocumentEvent::Axiom(Box::new(expected)))
    );
}

#[tokio::test]
async fn whole_class_lists_check_arity_budget_annotations_and_frame_boundaries() {
    for input in [
        "Ontology: DisjointClasses: <urn:A>",
        "Ontology: EquivalentClasses: <urn:A>,",
        "Ontology: Class: <urn:C> DisjointUnionOf: <urn:A>",
    ] {
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 0));
        assert!(matches!(
            reader.next_event().await,
            Ok(Some(DocumentEvent::Ontology(_)))
        ));
        if input.starts_with("Ontology: Class:") {
            assert!(matches!(
                reader.next_event().await,
                Ok(Some(DocumentEvent::Axiom(_)))
            ));
        }
        assert!(
            matches!(reader.next_event().await, Err(ReadError::Syntax { .. })),
            "{input}"
        );
        assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
    }

    let input = b"Ontology: Class: <urn:C> DisjointUnionOf: <urn:A>, <urn:B>, <urn:D>";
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
        Err(ReadError::AxiomOperandLimit { limit: 2, .. })
    ));
    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));

    let input = br#"Ontology: EquivalentClasses: Annotations: rdfs:label "a" <urn:A>, <urn:B>"#;
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 0));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadError::Unsupported { .. })
    ));

    let input = b"Ontology: Class: <urn:C> DisjointClasses: <urn:A>, <urn:B> SubClassOf: <urn:D>";
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 0));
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
        Err(ReadError::Syntax { .. })
    ));
}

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
        "Ontology: Class: <urn:C> HasKey: <urn:ex:knows>, <urn:ex:age>",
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
            matches!(reader.next_event().await, Err(ReadError::Syntax { .. })),
            "{input}"
        );
        assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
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
        Err(ReadError::AxiomOperandLimit { limit: 1, .. })
    ));
    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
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
        Err(ReadError::AmbiguousKeyProperty { offset: 33 })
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
                Err(ReadError::UnresolvedKeyProperty { .. })
            ),
            "{input}"
        );
    }

    let input = br#"Ontology: Class: <urn:C> HasKey: Annotations: rdfs:label "key" <urn:ex:age>"#;
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 0)).with_class_expressions(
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
        Err(ReadError::Unsupported { .. })
    ));
}

#[tokio::test]
async fn streams_domains_and_ranges_for_both_property_frame_types() {
    use owl_structural_model::{
        Axiom, ClassExpression, DataRange, Entity, ObjectPropertyExpression, OwlDatatype,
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
            DataRange::datatype(iri(OwlDatatype::Integer.as_str())),
        ),
        Axiom::data_property_range(age, DataRange::datatype(iri("urn:ageDatatype"))),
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
            expected
        ),)))
    );
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
}

#[tokio::test]
async fn refuses_unfinished_annotated_and_unconfigured_property_operands() {
    for input in [
        "Ontology: ObjectProperty: <urn:p> Domain: Annotations: rdfs:label \"l\" <urn:C>",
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
                Err(ReadError::Unsupported { .. })
            ),
            "{input}"
        );
        assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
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
        Err(ReadError::DataRange { .. })
    ));
    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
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
            matches!(reader.next_event().await, Err(ReadError::Syntax { .. })),
            "{input}"
        );
        assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
    }
    let input = br#"Ontology: ObjectProperty: <urn:p> InverseOf: Annotations: rdfs:label "inverse" <urn:q>"#;
    let mut reader = ManchesterReader::new(input.as_slice(), limits(64, 0));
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
        Err(ReadError::Unsupported { .. })
    ));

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
        Err(ReadError::AxiomOperandLimit { limit: 2, .. })
    ));
}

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
        Err(ReadError::ClassExpression { .. })
    ));
    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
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
                Err(ReadError::Syntax { .. })
            ));
        } else {
            assert_eq!(
                reader.next_event().await.unwrap(),
                Some(DocumentEvent::Axiom(Box::new(expected)))
            );
        }
    }
    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));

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
            Err(ReadError::Syntax { .. })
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
        Err(ReadError::AxiomOperandLimit { limit: 2, .. })
    ));
    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
    for input in [
        "Ontology: SameIndividual: <urn:a>, _:b",
        "Ontology: Individual: <urn:a> DifferentFrom: Annotations: rdfs:label \"x\" <urn:b>",
    ] {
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
            Err(ReadError::Unsupported { .. })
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
        Err(ReadError::Syntax { .. })
    ));
    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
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
                matches!(error, ReadError::Unsupported { .. }),
                "{fact}: {error}"
            );
        } else {
            assert!(matches!(error, ReadError::Syntax { .. }), "{fact}: {error}");
        }
        assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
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
        Err(ReadError::AxiomOperandLimit { limit: 1, .. })
    ));
}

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
        Err(ReadError::Syntax {
            expected: "one data range for the datatype definition",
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
        Err(ReadError::Syntax {
            expected: "at most one EquivalentTo: clause per datatype frame",
            ..
        })
    ));
}

#[tokio::test]
async fn datatype_definition_refuses_unconfigured_complex_and_annotated_operands() {
    for operand in [
        "integer and decimal",
        "Annotations: rdfs:label \"x\" integer",
    ] {
        let input = format!("Ontology: Datatype: <urn:d> EquivalentTo: {operand}");
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(128, 0));
        reader.next_event().await.unwrap();
        reader.next_event().await.unwrap();
        assert!(matches!(
            reader.next_event().await,
            Err(ReadError::Unsupported { keyword, .. }) if keyword == "EquivalentTo:"
        ));
    }
}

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
        Err(ReadError::Unsupported { keyword, .. }) if keyword == "anonymous annotation value"
    ));

    let invalid = b"Ontology: Annotations: rdfs:seeAlso _:bad.";
    let mut reader =
        ManchesterReader::new(invalid.as_slice(), limits(64, 0)).with_blank_scope(iri("urn:scope"));
    reader.next_event().await.unwrap();
    assert!(matches!(
        reader.next_event().await,
        Err(ReadError::Syntax {
            expected: "anonymous individual label",
            ..
        })
    ));

    let mut reader = ManchesterReader::new(no_scope.as_slice(), limits(64, 0))
        .with_blank_scope(iri(&format!("urn:{}", "x".repeat(64))));
    reader.next_event().await.unwrap();
    assert!(matches!(
        reader.next_event().await,
        Err(ReadError::TokenLimit { limit: 64, .. })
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
        Err(ReadError::Syntax { .. })
    ));
    assert!(matches!(reader.next_event().await, Err(ReadError::Stopped)));
}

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
                Err(ReadError::AxiomOperandLimit { limit: 2, .. })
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
                Err(ReadError::AnnotationDepthLimit { limit: 64, .. })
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
            Poll::Ready(Err(ReadError::AxiomOperandLimit { limit: 2, .. }))
        ));
        Poll::Ready(())
    })
    .await;
}
