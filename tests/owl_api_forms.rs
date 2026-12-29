//! Forms outside the W3C grammar, in files that the OWL API wrote.

mod outcome;

use std::sync::{Arc, Mutex};

use outcome::{expression_limits, iri, outcome, reader, same_outcome, size};
use owl_manchester_codec::{
    DeclarationFacts, Deviation, DocumentEvent, DocumentLimits, GrammarDeviation, ManchesterReader,
    ReadError,
};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, ClassExpression, Entity, KeyProperties,
    ObjectPropertyChain, ObjectPropertyExpression as Property, OwlLiteral,
    SubObjectPropertyExpression,
};

const FORMS: &str = include_str!("owl_api/forms.omn");
const RULE: &str = include_str!("owl_api/rule.omn");

const HEAD: &str = "Prefix: : <http://example.org/f#>\nOntology: <urn:o>\n\
    ObjectProperty: :p\nObjectProperty: :q\nDataProperty: :d\n";

fn limits() -> DocumentLimits {
    DocumentLimits {
        token_bytes: size(300),
        prefixes: 8,
    }
}

fn name(local: &str) -> iri_rfc3987::Iri<String> {
    iri(&format!("http://example.org/f#{local}"))
}

fn class(local: &str) -> ClassExpression {
    ClassExpression::named(name(local))
}

fn some(property: &str, filler: &str) -> ClassExpression {
    ClassExpression::object_some_values_from(Property::named(name(property)), class(filler))
}

fn property(local: &str) -> Property {
    Property::named(name(local))
}

fn inverse(local: &str) -> Property {
    Property::inverse_of(name(local))
}

fn note(kind: &str, text: &str) -> AxiomAnnotations {
    let kind = iri(&format!("http://www.w3.org/2000/01/rdf-schema#{kind}"));
    let value = AnnotationValue::Literal(OwlLiteral::string(text));
    AxiomAnnotations::new(vec![Annotation::new(kind, value)])
}

type Reported = Arc<Mutex<Vec<Deviation>>>;

/// Everything in `document`, read in two passes, and the reported forms.
async fn read(document: &str) -> (Vec<DocumentEvent>, Vec<Deviation>) {
    let mut first = ManchesterReader::new(document.as_bytes(), limits())
        .with_owl_api_forms(|form| panic!("reported in the first pass: {form:?}"));
    let declared = first.declared_properties(size(1 << 16)).await.unwrap();
    let reported = Reported::default();
    let sink = Arc::clone(&reported);
    let mut reader = ManchesterReader::new(document.as_bytes(), limits())
        .with_declared_properties(expression_limits(), None, declared)
        .with_owl_api_forms(move |form| sink.lock().unwrap().push(form));
    let mut events = Vec::new();
    while let Some(event) = reader.next_event().await.unwrap() {
        events.push(event);
    }
    drop(reader);
    let mut found = DeclarationFacts::new();
    for event in &events {
        if let DocumentEvent::Axiom(axiom) = event {
            found.observe(axiom);
        }
    }
    let summary = ManchesterReader::new(document.as_bytes(), limits())
        .with_owl_api_forms(|form| panic!("reported in the summary: {form:?}"))
        .summary(size(1 << 16))
        .await
        .unwrap();
    assert_eq!(summary.declarations(), &found);
    (
        events,
        Arc::into_inner(reported).unwrap().into_inner().unwrap(),
    )
}

/// The axioms of `events`: the entities declared without annotations, and all
/// others.
fn axioms(events: Vec<DocumentEvent>) -> (Vec<Axiom>, Vec<Axiom>) {
    let axioms = events.into_iter().filter_map(|event| match event {
        DocumentEvent::Axiom(axiom) => Some(*axiom),
        _ => None,
    });
    axioms.partition(
        |axiom| matches!(axiom, Axiom::Declaration { annotations, .. } if annotations.is_empty()),
    )
}

#[tokio::test]
async fn a_file_of_the_owl_api_gives_the_axioms_that_it_was_written_from() {
    let (events, _) = read(FORMS).await;
    let (declared, others) = axioms(events);
    let rdf = "http://www.w3.org/1999/02/22-rdf-syntax-ns#PlainLiteral";
    let rdfs = |local: &str| iri(&format!("http://www.w3.org/2000/01/rdf-schema#{local}"));
    assert_eq!(
        declared,
        [
            Entity::annotation_property(rdfs("comment")),
            Entity::annotation_property(rdfs("label")),
            Entity::datatype(iri(rdf)),
            Entity::object_property(name("p")),
            Entity::object_property(name("q")),
            Entity::object_property(name("r")),
            Entity::data_property(name("d")),
            Entity::class(name("A")),
            Entity::class(name("B")),
            Entity::class(name("C")),
            Entity::class(name("K2")),
            Entity::class(name("K")),
        ]
        .map(Axiom::declaration)
    );
    let sub_property = |sub, of| Axiom::sub_object_property_of(sub, of);
    let single = SubObjectPropertyExpression::Property;
    let chain = ObjectPropertyChain::try_new(vec![property("q"), property("r")]).unwrap();
    let equivalent = |a, b| Axiom::equivalent_object_properties(vec![a, b]).unwrap();
    let disjoint = |a, b| Axiom::disjoint_object_properties(vec![a, b]).unwrap();
    let both = ClassExpression::object_intersection_of(vec![class("A"), class("B")]).unwrap();
    assert_eq!(
        others,
        [
            Axiom::declaration(Entity::object_property(name("np")))
                .with_annotations(note("comment", "property note")),
            sub_property(single(inverse("p")), property("q")),
            equivalent(inverse("p"), property("r")),
            sub_property(SubObjectPropertyExpression::Chain(chain), inverse("p")),
            Axiom::functional_object_property(inverse("p")),
            Axiom::object_property_domain(inverse("p"), class("A")),
            Axiom::object_property_range(inverse("p"), class("B")),
            Axiom::inverse_object_properties(property("q"), inverse("r")),
            disjoint(inverse("q"), inverse("r")),
            Axiom::transitive_object_property(inverse("q")),
            equivalent(property("r"), inverse("p")),
            disjoint(inverse("r"), inverse("q")),
            Axiom::inverse_object_properties(inverse("r"), property("q")),
            Axiom::declaration(Entity::data_property(name("dp")))
                .with_annotations(note("label", "the data property")),
            Axiom::has_key(
                class("K2"),
                KeyProperties::try_new(vec![property("p"), inverse("q")], vec![]).unwrap(),
            )
            .with_annotations(note("comment", "key note")),
            Axiom::has_key(
                class("K"),
                KeyProperties::try_new(vec![property("p"), property("q")], vec![name("d")])
                    .unwrap(),
            ),
            Axiom::declaration(Entity::class(name("N")))
                .with_annotations(note("comment", "declared with a note")),
            Axiom::declaration(Entity::named_individual(name("i")))
                .with_annotations(note("label", "the individual")),
            Axiom::sub_class_of(some("p", "A"), class("B")),
            Axiom::sub_class_of(some("p", "A"), some("q", "C")),
            Axiom::sub_class_of(both, class("C")).with_annotations(note("comment", "gci note")),
        ]
    );
}

#[tokio::test]
async fn every_form_is_reported_with_its_place_and_entity() {
    use GrammarDeviation::*;

    let (_, reported) = read(FORMS).await;
    let lines = FORMS.lines().collect::<Vec<_>>();
    let seen = reported
        .iter()
        .map(|form| {
            let line = usize::try_from(form.position.line().get()).unwrap();
            let before = lines[..line - 1]
                .iter()
                .map(|line| line.len() + 1)
                .sum::<usize>();
            let column = usize::try_from(form.position.byte_offset()).unwrap() - before;
            (
                form.construct,
                &lines[line - 1][column..],
                form.subject.clone(),
            )
        })
        .collect::<Vec<_>>();
    let annotated = |text, entity| (AnnotationsBeforeName, text, Some(entity));
    let property = |text| (InversePropertyFrame, text, None);
    assert_eq!(
        seen,
        [
            annotated(
                "Annotations: rdfs:comment \"property note\"",
                Entity::object_property(name("np"))
            ),
            property("inverse (<http://example.org/f#p>)"),
            property("inverse (<http://example.org/f#q>)"),
            property("inverse (<http://example.org/f#r>)"),
            annotated(
                "Annotations: rdfs:label \"the data property\"",
                Entity::data_property(name("dp"))
            ),
            (KeyCommas, ", ", Some(Entity::class(name("K2")))),
            (KeyCommas, ", ", Some(Entity::class(name("K")))),
            annotated(
                "Annotations: rdfs:comment \"declared with a note\"",
                Entity::class(name("N"))
            ),
            annotated(
                "Annotations: rdfs:label \"the individual\"",
                Entity::named_individual(name("i"))
            ),
            (
                ClassExpressionFrame,
                "<http://example.org/f#p> some <http://example.org/f#A>",
                None
            ),
            (ClassExpressionFrame, "<http://example.org/f#A>", None),
        ]
    );
}

/// What reading `rest` gives, however it arrives.
async fn with_forms(rest: &str) -> outcome::Outcome {
    let document = format!("{HEAD}{rest}");
    same_outcome(document.as_bytes(), limits(), |reader| {
        reader.with_owl_api_forms(|_| {})
    })
    .await
}

#[tokio::test]
async fn reads_do_not_change_the_result() {
    let seen = same_outcome(FORMS.as_bytes(), limits(), |reader| {
        reader.with_owl_api_forms(|_| {})
    })
    .await;
    assert_eq!(seen.failure, None);
    assert_eq!(seen.events.len(), 6 + 1 + 33 + 1);
}

/// Released versions of the OWL API write the parentheses, later ones do not:
/// <https://github.com/owlcs/owlapi/issues/1184>.
#[tokio::test]
async fn an_inverse_frame_needs_no_parentheses() {
    for subject in [
        "inverse (<http://example.org/f#p>)",
        "inverse <http://example.org/f#p>",
        "inverse :p",
    ] {
        let document = format!("{HEAD}ObjectProperty: {subject}\n Domain: :A\n Class: :E");
        let (events, reported) = read(&document).await;
        let axioms: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                DocumentEvent::Axiom(axiom) => Some(axiom.as_ref()),
                _ => None,
            })
            .collect();
        assert_eq!(
            axioms,
            [
                // Those of `HEAD`: the frame itself declares nothing.
                &Axiom::declaration(Entity::object_property(name("p"))),
                &Axiom::declaration(Entity::object_property(name("q"))),
                &Axiom::declaration(Entity::data_property(name("d"))),
                &Axiom::object_property_domain(inverse("p"), class("A")),
                &Axiom::declaration(Entity::class(name("E"))),
            ],
            "{subject}"
        );
        assert_eq!(reported.len(), 1, "{subject}");
        assert_eq!(
            reported[0].construct,
            GrammarDeviation::InversePropertyFrame
        );
        let place = reported[0].position.byte_offset();
        assert!(document[usize::try_from(place).unwrap()..].starts_with(subject));
    }
}

#[tokio::test]
async fn an_expression_after_class_can_have_every_shape() {
    for (expression, expected) in [
        (":p some :A", some("p", "A")),
        ("(:p some :A)", some("p", "A")),
        ("(:A)", class("A")),
        ("not :A", ClassExpression::object_complement_of(class("A"))),
        (
            "inverse (:p) some :A",
            ClassExpression::object_some_values_from(inverse("p"), class("A")),
        ),
        (
            ":A # first\n # second\n and\n :B",
            ClassExpression::object_intersection_of(vec![class("A"), class("B")]).unwrap(),
        ),
        (
            "<http://example.org/f#p> # a comment\n some :A",
            some("p", "A"),
        ),
    ] {
        let seen = with_forms(&format!(
            "Class: {expression}\n SubClassOf: :B, :C DisjointWith: :D HasKey: :p\n Class: :E"
        ))
        .await;
        assert_eq!(seen.failure, None, "{expression}");
        let (declared, others) = axioms(seen.events);
        // Nothing in the expression is declared a class.
        assert_eq!(
            declared[3..],
            [Axiom::declaration(Entity::class(name("E")))],
            "{expression}"
        );
        let keys = KeyProperties::try_new(vec![property("p")], vec![]).unwrap();
        assert_eq!(
            others,
            [
                Axiom::sub_class_of(expected.clone(), class("B")),
                Axiom::sub_class_of(expected.clone(), class("C")),
                Axiom::disjoint_classes(vec![expected.clone(), class("D")]).unwrap(),
                Axiom::has_key(expected, keys),
            ],
            "{expression}"
        );
    }
}

/// The error of reading `rest` after [`HEAD`], and the text at its place.
async fn refused(rest: &str, forms: bool) -> (String, String) {
    let document = format!("{HEAD}{rest}");
    let mut reader = reader(document.as_bytes(), 7, limits());
    if forms {
        reader = reader.with_owl_api_forms(|_| {});
    }
    loop {
        match reader.next_event().await {
            Ok(event) => assert!(event.is_some(), "accepted {rest}"),
            Err(failure) => {
                let at = failure.position.unwrap().byte_offset();
                let at = document[usize::try_from(at).unwrap()..].to_owned();
                return (failure.error.to_string(), at);
            }
        }
    }
}

#[tokio::test]
async fn without_the_setting_the_error_names_the_form_and_the_setting() {
    for (rest, form, at) in [
        ("Class: :K HasKey: :p, :q", "a comma between", ", :q"),
        ("Class: :p some :A", "a class expression", "some :A"),
        ("Class: (:p some :A)", "a class expression", "(:p"),
        ("Class: not :A", "a class expression", "not"),
        (
            "ObjectProperty: inverse (:p)",
            "an inverse property",
            "inverse",
        ),
        (
            "Class: Annotations: :n \"x\" :A",
            "annotations before the name",
            "Annotations:",
        ),
    ] {
        let (error, place) = refused(rest, false).await;
        assert!(
            error.starts_with(&format!("not in the W3C grammar: {form}")),
            "{error}"
        );
        assert!(error.contains("with_owl_api_forms"), "{error}");
        assert!(place.starts_with(at), "{rest}: {place}");
    }
}

#[tokio::test]
async fn the_first_pass_refuses_the_forms_of_a_property_frame() {
    for rest in [
        "ObjectProperty: inverse (:p)",
        "ObjectProperty: Annotations: :n \"x\" :r",
    ] {
        let document = format!("{HEAD}{rest}");
        let mut first = ManchesterReader::new(document.as_bytes(), limits());
        let failure = first.declared_properties(size(4096)).await.unwrap_err();
        assert!(matches!(failure.error, ReadError::OwlApiForm { .. }));
        assert_eq!(failure.position.unwrap().line().get(), 6);
    }
}

/// An anonymous individual in the annotations needs no scope in the first
/// pass, which drops them.
#[tokio::test]
async fn the_first_pass_finds_a_name_after_annotations() {
    let document = format!("{HEAD}ObjectProperty: Annotations: :n _:b, :n \"x\" :late");
    let mut first = ManchesterReader::new(document.as_bytes(), limits()).with_owl_api_forms(|_| {});
    let declared = first.declared_properties(size(4096)).await.unwrap();
    assert!(!declared.kinds_of(&name("late")).is_empty());
    assert!(declared.kinds_of(&name("n")).is_empty());
}

#[tokio::test]
async fn a_malformed_form_is_an_error_at_its_place() {
    for (rest, expected, at) in [
        ("Class: :K HasKey: :p :q, :d", "expected no comma", ", :d"),
        ("Class: :K HasKey: :p, :q :d", "expected comma", ":d"),
        (
            "Class: :K HasKey: :p, :q,",
            "expected key property expression after",
            ",",
        ),
        (
            "Class: :K HasKey: :p,, :q",
            "expected key property expression",
            ", :q",
        ),
        (
            "Class: :K HasKey: , :q",
            "expected key property expression",
            ", :q",
        ),
        (
            "Class: :p some :A, :B",
            "expected one class expression",
            ", :B",
        ),
        ("Class: :p some", "class operand", ""),
        (
            "Class: :p some :A Annotations: :n \"x\"",
            "expected name as the subject",
            "Annotations:",
        ),
        (
            "Class: :p some :A DisjointUnionOf: :B, :C",
            "expected class name",
            "DisjointUnionOf:",
        ),
        (
            "ObjectProperty: inverse (:p) Annotations: :n \"x\"",
            "expected name as the subject",
            "Annotations:",
        ),
        (
            "Class: Annotations: :n \"x\" :p some :A",
            "expected name after the annotations",
            ":p some",
        ),
        (
            "Individual: Annotations: :n \"x\" _:b",
            "expected name after the annotations",
            "_:b",
        ),
        (
            "DataProperty: inverse (:p)",
            "`inverse` cannot stand here",
            "inverse",
        ),
        ("Class: _:b some :A", "expected", "_:b"),
    ] {
        let (error, place) = refused(rest, true).await;
        assert!(error.starts_with(expected), "{rest}: {error}");
        assert!(place.starts_with(at), "{rest}: {place}");
    }
}

#[tokio::test]
async fn an_expression_needs_the_property_roles() {
    let document = format!("{HEAD}Class: :p some :A");
    let mut reader =
        ManchesterReader::new(document.as_bytes(), limits()).with_owl_api_forms(|_| {});
    let failure = loop {
        match reader.next_event().await {
            Ok(event) => assert!(event.is_some()),
            Err(failure) => break failure,
        }
    };
    assert!(
        failure
            .to_string()
            .contains("class expression after Class:")
    );
}

/// The least limit of an event with which the frame `rest` is read.
async fn least_event_bytes(rest: &str) -> usize {
    let document = format!("{HEAD}{rest}");
    for limit in (300..6000).step_by(4) {
        let reader = reader(document.as_bytes(), 7, limits())
            .with_owl_api_forms(|_| {})
            .with_event_bytes_limit(size(limit));
        match outcome(reader).await.failure {
            None => return limit,
            Some((error, _)) => assert!(error.contains("EventLimit"), "{error}"),
        }
    }
    panic!("{rest} needs more");
}

/// Every axiom of the frame holds the expression, so each one counts it.
#[tokio::test]
async fn the_expression_counts_in_every_event() {
    let expression = least_event_bytes("Class: :p some :A").await;
    let name = least_event_bytes("Class: :A SubClassOf: :B").await;
    let both = least_event_bytes("Class: :p some :A SubClassOf: :B").await;
    assert!(expression > 256 && name > 256);
    assert!(both >= expression + 256, "{both}, {expression} alone");
    let two = least_event_bytes("Class: :p some :A SubClassOf: :B, :C DisjointWith: :B").await;
    assert_eq!(two, both);
}

#[tokio::test]
async fn a_rule_is_named_in_both_passes() {
    let mut first = ManchesterReader::new(RULE.as_bytes(), limits()).with_owl_api_forms(|_| {});
    let failure = first.declared_properties(size(4096)).await.unwrap_err();
    assert_eq!(
        failure.to_string(),
        format!(
            "line 19, byte {}: unsupported Manchester production \"Rule:\"",
            RULE.find("Rule:").unwrap()
        )
    );
    let seen = same_outcome(RULE.as_bytes(), limits(), |reader| reader).await;
    let position = failure.position.unwrap();
    assert_eq!(seen.failure.unwrap().1, position);
}

#[tokio::test]
async fn a_construct_that_is_not_read_ends_every_clause() {
    for keyword in [
        "Rule:",
        "ValuePartition:",
        "SuperClassOf:",
        "SuperPropertyOf:",
        "Individuals:",
    ] {
        for before in [
            "",
            "Class: :A",
            "Class: :A SubClassOf: :B",
            "Class: :A SubClassOf:",
            "Class: :A HasKey: :p",
            "ObjectProperty: :r SubPropertyOf: :p",
            "DataProperty: :d Range: integer",
            "Individual: :i Facts: :p :j",
        ] {
            let (error, at) = refused(&format!("{before} {keyword} ?x"), false).await;
            assert_eq!(
                error,
                format!("unsupported Manchester production {keyword:?}"),
                "{before}"
            );
            assert!(at.starts_with(keyword), "{before}: {at}");
        }
    }
}

#[tokio::test]
async fn a_declared_prefix_like_such_a_keyword_is_ambiguous_only_alone() {
    let head = "Prefix: : <urn:e:> Prefix: Rule: <urn:r:> Ontology: <urn:o> Class: :A ";
    let read = |rest: &str| {
        let document = format!("{head}{rest}");
        async move { outcome(reader(document.as_bytes(), 7, limits())).await }
    };
    let seen = read("SubClassOf: Rule:x").await;
    assert_eq!(seen.failure, None);
    assert_eq!(
        axioms(seen.events).1,
        [Axiom::sub_class_of(
            ClassExpression::named(iri("urn:e:A")),
            ClassExpression::named(iri("urn:r:x")),
        )]
    );
    for rest in [
        "Rule: :A(?x)",
        "SubClassOf: Rule:",
        "SubClassOf: :B Rule: :A(?x)",
    ] {
        let failure = read(rest).await.failure.unwrap().0;
        assert!(failure.contains("AmbiguousKeyword"), "{rest}: {failure}");
    }
}

/// The writer gives such a name in full, so that it can be read back.
#[tokio::test]
async fn the_writer_shortens_a_name_only_if_it_can_be_read_back() {
    use owl_manchester_codec::{ManchesterWriter, RenderLimits};
    use owl_structural_model::OntologyId;

    let limits = RenderLimits {
        output_bytes: size(4096),
        iri_bytes: size(300),
        depth: 8,
    };
    let mut writer = ManchesterWriter::new(Vec::new(), limits).unwrap();
    let declared = |local| Axiom::declaration(Entity::class(iri(local)));
    for event in [
        DocumentEvent::Prefix {
            name: "Rule".to_owned(),
            namespace: iri("urn:r:"),
        },
        DocumentEvent::Ontology(OntologyId::anonymous()),
        DocumentEvent::Axiom(Box::new(declared("urn:r:"))),
        DocumentEvent::Axiom(Box::new(declared("urn:r:x"))),
        DocumentEvent::End,
    ] {
        writer.write_event(&event).await.unwrap();
    }
    let written = String::from_utf8(writer.finish().unwrap()).unwrap();
    assert!(written.contains("Class: <urn:r:>"), "{written}");
    assert!(written.contains("Class: Rule:x"), "{written}");
    let read = outcome(reader(written.as_bytes(), 7, self::limits())).await;
    assert_eq!(read.failure, None);
    let (declared, _) = axioms(read.events);
    assert_eq!(
        declared,
        ["urn:r:", "urn:r:x"].map(|local| Axiom::declaration(Entity::class(iri(local))))
    );
}
