use std::{future::poll_fn, num::NonZeroUsize, task::Poll};

use owl_manchester_codec::{DocumentEvent, ManchesterReader, ReadError, ReadFailure};
use tokio::io::{AsyncWriteExt, duplex};

use super::common::{class_limits, iri, limits, property_role};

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
        Err(ReadFailure { error: ReadError::ClassExpression { offset, error: ParseError::UnresolvedProperty { offset: 1, .. } }, .. }) if offset == start
    ));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::Stopped,
            ..
        })
    ));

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
        Err(ReadFailure {
            error: ReadError::Syntax { .. },
            ..
        })
    ));
}
