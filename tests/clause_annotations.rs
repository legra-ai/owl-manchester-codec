use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_manchester_codec::{
    DocumentEvent, DocumentLimits, Limits, ManchesterReader, NameRole, ReadError,
};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, AxiomKind, ClassExpression, DataRange,
    Individual, KeyProperties, ObjectPropertyChain, ObjectPropertyExpression, OwlLiteral,
    SubObjectPropertyExpression, UnaryDataRange,
};

const LABEL: &str = "http://www.w3.org/2000/01/rdf-schema#label";

fn iri(text: &str) -> Iri<String> {
    Iri::parse_owned(text.to_owned()).unwrap()
}

fn label(text: &str) -> AxiomAnnotations {
    AxiomAnnotations::new(vec![Annotation::new(
        iri(LABEL),
        AnnotationValue::Literal(OwlLiteral::string(text.to_owned())),
    )])
}

fn class(text: &str) -> ClassExpression {
    ClassExpression::named(iri(text))
}

fn object(text: &str) -> ObjectPropertyExpression {
    ObjectPropertyExpression::named(iri(text))
}

fn individual(text: &str) -> Individual {
    Individual::named(iri(text))
}

fn property_role(property: &Iri<String>, role: NameRole) -> bool {
    matches!(
        (property.as_str(), role),
        ("urn:ex:knows", NameRole::ObjectProperty) | ("urn:ex:age", NameRole::DataProperty)
    )
}

fn reader(input: &str, complex: bool) -> ManchesterReader<&[u8]> {
    let limits = DocumentLimits {
        token_bytes: NonZeroUsize::new(128).unwrap(),
        prefixes: 4,
    };
    let reader = ManchesterReader::new(input.as_bytes(), limits);
    if !complex {
        return reader;
    }
    let class_limits = Limits {
        input_bytes: NonZeroUsize::new(256).unwrap(),
        iri_bytes: NonZeroUsize::new(128).unwrap(),
        depth: 8,
    };
    reader.with_class_expressions(class_limits, None, property_role)
}

/// Read every non-declaration axiom up to the required `End` event.
async fn axioms(input: &str, complex: bool) -> Vec<Axiom> {
    let mut reader = reader(input, complex);
    let mut axioms = Vec::new();
    loop {
        match reader.next_event().await.unwrap().unwrap() {
            DocumentEvent::Axiom(axiom) if axiom.kind() != AxiomKind::Declaration => {
                axioms.push(*axiom);
            }
            DocumentEvent::End => return axioms,
            _ => {}
        }
    }
}

async fn both_modes(input: &str, expected: &[Axiom]) {
    for complex in [false, true] {
        assert_eq!(
            axioms(input, complex).await,
            expected,
            "{input} complex={complex}"
        );
    }
}

#[tokio::test]
async fn class_clause_operands_carry_their_own_annotations() {
    let input = r#"Ontology: Class: <urn:C>
        SubClassOf: Annotations: rdfs:label "a", rdfs:label "b" <urn:A>, <urn:B>
        EquivalentTo: Annotations: rdfs:label "e" <urn:E>
        DisjointWith: <urn:D>, Annotations: rdfs:label "d" <urn:F>
        Annotations: rdfs:label "frame""#;
    let two = AxiomAnnotations::new(vec![
        label("a").as_slice()[0].clone(),
        label("b").as_slice()[0].clone(),
    ]);
    let c = || class("urn:C");
    let expected = [
        Axiom::sub_class_of(c(), class("urn:A")).with_annotations(two),
        Axiom::sub_class_of(c(), class("urn:B")),
        Axiom::equivalent_classes(vec![c(), class("urn:E")])
            .unwrap()
            .with_annotations(label("e")),
        Axiom::disjoint_classes(vec![c(), class("urn:D")]).unwrap(),
        Axiom::disjoint_classes(vec![c(), class("urn:F")])
            .unwrap()
            .with_annotations(label("d")),
        Axiom::annotation_assertion(
            iri(LABEL),
            owl_structural_model::AnnotationSubject::Iri(iri("urn:C")),
            AnnotationValue::Literal(OwlLiteral::string("frame".to_owned())),
        ),
    ];
    both_modes(input, &expected).await;
}

#[tokio::test]
async fn complex_operands_accept_nested_annotations() {
    let input = r#"Ontology: Class: <urn:C> SubClassOf:
        Annotations: Annotations: rdfs:label "meta" rdfs:label "x" <urn:ex:knows> some <urn:D>"#;
    let nested = AxiomAnnotations::new(vec![
        Annotation::new(
            iri(LABEL),
            AnnotationValue::Literal(OwlLiteral::string("x".to_owned())),
        )
        .with_annotations(label("meta")),
    ]);
    let filler = ClassExpression::object_some_values_from(object("urn:ex:knows"), class("urn:D"));
    assert_eq!(
        axioms(input, true).await,
        [Axiom::sub_class_of(class("urn:C"), filler).with_annotations(nested)]
    );
}

#[tokio::test]
async fn property_clause_operands_carry_their_own_annotations() {
    let input = r#"Ontology: ObjectProperty: <urn:p>
        Domain: Annotations: rdfs:label "dom" <urn:A>
        Range: Annotations: rdfs:label "rng" <urn:B>
        SubPropertyOf: Annotations: rdfs:label "sub" <urn:q>
        EquivalentTo: Annotations: rdfs:label "eq" inverse <urn:r>
        DisjointWith: <urn:s>, Annotations: rdfs:label "dis" <urn:t>
        InverseOf: Annotations: rdfs:label "inv" <urn:u>
        Characteristics: Functional, Annotations: rdfs:label "tr" Transitive
        SubPropertyChain: Annotations: rdfs:label "chain" <urn:a> o <urn:b>
        DataProperty: <urn:d>
        Domain: Annotations: rdfs:label "ddom" <urn:A>
        Range: Annotations: rdfs:label "drng" integer
        Characteristics: Annotations: rdfs:label "fn" Functional
        SubPropertyOf: Annotations: rdfs:label "dsub" <urn:e>"#;
    let p = || object("urn:p");
    let chain = ObjectPropertyChain::try_new(vec![object("urn:a"), object("urn:b")]).unwrap();
    let integer = iri("http://www.w3.org/2001/XMLSchema#integer");
    let expected = [
        Axiom::object_property_domain(p(), class("urn:A")).with_annotations(label("dom")),
        Axiom::object_property_range(p(), class("urn:B")).with_annotations(label("rng")),
        Axiom::sub_object_property_of(SubObjectPropertyExpression::Property(p()), object("urn:q"))
            .with_annotations(label("sub")),
        Axiom::equivalent_object_properties(vec![
            p(),
            ObjectPropertyExpression::inverse_of(iri("urn:r")),
        ])
        .unwrap()
        .with_annotations(label("eq")),
        Axiom::disjoint_object_properties(vec![p(), object("urn:s")]).unwrap(),
        Axiom::disjoint_object_properties(vec![p(), object("urn:t")])
            .unwrap()
            .with_annotations(label("dis")),
        Axiom::inverse_object_properties(p(), object("urn:u")).with_annotations(label("inv")),
        Axiom::functional_object_property(p()),
        Axiom::transitive_object_property(p()).with_annotations(label("tr")),
        Axiom::sub_object_property_of(SubObjectPropertyExpression::Chain(chain), p())
            .with_annotations(label("chain")),
        Axiom::data_property_domain(iri("urn:d"), class("urn:A")).with_annotations(label("ddom")),
        Axiom::data_property_range(iri("urn:d"), UnaryDataRange::datatype(integer))
            .with_annotations(label("drng")),
        Axiom::functional_data_property(iri("urn:d")).with_annotations(label("fn")),
        Axiom::sub_data_property_of(iri("urn:d"), iri("urn:e")).with_annotations(label("dsub")),
    ];
    both_modes(input, &expected).await;
}

#[tokio::test]
async fn individual_datatype_annotation_property_and_key_clauses_carry_annotations() {
    let input = r#"Ontology: Individual: <urn:i>
        Types: Annotations: rdfs:label "ty" <urn:A>
        SameAs: Annotations: rdfs:label "same" <urn:j>
        DifferentFrom: <urn:k>, Annotations: rdfs:label "diff" <urn:l>
        Datatype: <urn:dt> EquivalentTo: Annotations: rdfs:label "def" integer
        AnnotationProperty: <urn:ap>
        Domain: Annotations: rdfs:label "apd" <urn:A>
        Range: Annotations: rdfs:label "apr" <urn:B>
        SubPropertyOf: Annotations: rdfs:label "aps" <urn:aq>"#;
    let i = || individual("urn:i");
    let integer = iri("http://www.w3.org/2001/XMLSchema#integer");
    let expected = [
        Axiom::class_assertion(class("urn:A"), i()).with_annotations(label("ty")),
        Axiom::same_individual(vec![i(), individual("urn:j")])
            .unwrap()
            .with_annotations(label("same")),
        Axiom::different_individuals(vec![i(), individual("urn:k")]).unwrap(),
        Axiom::different_individuals(vec![i(), individual("urn:l")])
            .unwrap()
            .with_annotations(label("diff")),
        Axiom::datatype_definition(iri("urn:dt"), DataRange::datatype(integer))
            .with_annotations(label("def")),
        Axiom::annotation_property_domain(iri("urn:ap"), iri("urn:A"))
            .with_annotations(label("apd")),
        Axiom::annotation_property_range(iri("urn:ap"), iri("urn:B"))
            .with_annotations(label("apr")),
        Axiom::sub_annotation_property_of(iri("urn:ap"), iri("urn:aq"))
            .with_annotations(label("aps")),
    ];
    both_modes(input, &expected).await;

    let input = r#"Ontology: Class: <urn:C> HasKey: Annotations: rdfs:label "key" <urn:ex:age>
        DisjointUnionOf: Annotations: rdfs:label "union" <urn:A>, <urn:B>"#;
    let key = KeyProperties::try_new(Vec::new(), vec![iri("urn:ex:age")]).unwrap();
    assert_eq!(
        axioms(input, true).await,
        [
            Axiom::has_key(class("urn:C"), key).with_annotations(label("key")),
            Axiom::disjoint_union(iri("urn:C"), vec![class("urn:A"), class("urn:B")])
                .unwrap()
                .with_annotations(label("union")),
        ]
    );
}

#[tokio::test]
async fn miscellaneous_lists_take_leading_annotations() {
    let input = r#"Ontology:
        EquivalentClasses: Annotations: rdfs:label "eq" <urn:A>, <urn:B>
        DisjointClasses: Annotations: rdfs:label "dis" <urn:A>, <urn:B>, <urn:C>
        SameIndividual: Annotations: rdfs:label "same" <urn:a>, <urn:b>
        DifferentIndividuals: Annotations: rdfs:label "diff" <urn:a>, <urn:b>"#;
    let expected = [
        Axiom::equivalent_classes(vec![class("urn:A"), class("urn:B")])
            .unwrap()
            .with_annotations(label("eq")),
        Axiom::disjoint_classes(vec![class("urn:A"), class("urn:B"), class("urn:C")])
            .unwrap()
            .with_annotations(label("dis")),
        Axiom::same_individual(vec![individual("urn:a"), individual("urn:b")])
            .unwrap()
            .with_annotations(label("same")),
        Axiom::different_individuals(vec![individual("urn:a"), individual("urn:b")])
            .unwrap()
            .with_annotations(label("diff")),
    ];
    both_modes(input, &expected).await;
}

#[tokio::test]
async fn refuses_annotations_after_the_first_list_operand_or_without_an_operand() {
    for (input, complex) in [
        (
            r#"Ontology: EquivalentClasses: <urn:A>, Annotations: rdfs:label "x" <urn:B>"#,
            false,
        ),
        (
            r#"Ontology: EquivalentClasses: <urn:A>, Annotations: rdfs:label "x" <urn:B>"#,
            true,
        ),
        (
            r#"Ontology: SameIndividual: <urn:a>, Annotations: rdfs:label "x" <urn:b>"#,
            false,
        ),
        (
            r#"Ontology: ObjectProperty: <urn:p> SubPropertyChain: <urn:a> o Annotations: rdfs:label "x" <urn:b>"#,
            false,
        ),
        (
            r#"Ontology: Class: <urn:C> SubClassOf: Annotations: rdfs:label "x""#,
            true,
        ),
        (
            r#"Ontology: Class: <urn:C> SubClassOf: Annotations: rdfs:label "x""#,
            false,
        ),
    ] {
        let mut reader = reader(input, complex);
        let error = loop {
            match reader.next_event().await {
                Ok(Some(DocumentEvent::End)) => panic!("accepted {input}"),
                Ok(_) => {}
                Err(error) => break error,
            }
        };
        assert!(
            matches!(error.error, ReadError::Syntax { .. }),
            "{input}: {error}"
        );
    }
}

#[tokio::test]
async fn emits_an_annotated_operand_before_the_next_operand_arrives() {
    let (mut writer, source) = tokio::io::duplex(256);
    let limits = DocumentLimits {
        token_bytes: NonZeroUsize::new(128).unwrap(),
        prefixes: 0,
    };
    let mut reader = ManchesterReader::new(source, limits);
    tokio::io::AsyncWriteExt::write_all(
        &mut writer,
        br#"Ontology: Class: <urn:C> SubClassOf: Annotations: <urn:l> "a" <urn:A>,"#,
    )
    .await
    .unwrap();
    reader.next_event().await.unwrap();
    reader.next_event().await.unwrap();
    let annotation = AxiomAnnotations::new(vec![Annotation::new(
        iri("urn:l"),
        AnnotationValue::Literal(OwlLiteral::string("a".to_owned())),
    )]);
    assert_eq!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Axiom(Box::new(
            Axiom::sub_class_of(class("urn:C"), class("urn:A")).with_annotations(annotation)
        )))
    );
}
