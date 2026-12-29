use std::num::NonZeroUsize;

use owl_manchester_codec::{Name, NameRole, ParseError, parse_class_expression};
use owl_structural_model::{ClassExpression, ObjectPropertyExpression};

use super::common::{iri, options, resolve};

#[test]
fn boolean_precedence_and_restriction_scope_match_owl() {
    let actual = parse_class_expression(
        "Person and ex:hasChild some Doctor or not Nurse",
        options(16),
        resolve,
    )
    .unwrap();

    let conjunction = ClassExpression::object_intersection_of(vec![
        ClassExpression::named(iri("urn:test:Person")),
        ClassExpression::object_some_values_from(
            ObjectPropertyExpression::named(iri("urn:test:hasChild")),
            ClassExpression::named(iri("urn:test:Doctor")),
        ),
    ])
    .unwrap();
    let expected = ClassExpression::object_union_of(vec![
        conjunction,
        ClassExpression::object_complement_of(ClassExpression::named(iri("urn:test:Nurse"))),
    ])
    .unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn reads_grouped_inverse_restriction_with_full_iri_and_comment() {
    let actual = parse_class_expression(
        "inverse hasChild only (Ärztin # grouping\n or <urn:test:Doctor#class>)",
        options(16),
        resolve,
    )
    .unwrap();
    let expected = ClassExpression::object_all_values_from(
        ObjectPropertyExpression::inverse_of(iri("urn:test:hasChild")),
        ClassExpression::object_union_of(vec![
            ClassExpression::named(iri("urn:test:Ärztin")),
            ClassExpression::named(iri("urn:test:Doctor#class")),
        ])
        .unwrap(),
    );
    assert_eq!(actual, expected);
}

#[test]
fn rejects_type_mismatch_and_never_reinterprets_explicit_iri() {
    assert!(matches!(
        parse_class_expression("Person some Doctor", options(16), resolve),
        Err(ParseError::UnresolvedProperty { offset: 0, .. })
    ));
    assert!(matches!(
        parse_class_expression("<urn:explicit>", options(16), |_, _| Some(iri(
            "urn:renamed"
        ))),
        Err(ParseError::ResolutionMismatch { offset: 0 })
    ));
}

#[test]
fn bounds_input_recursion_and_resolver_outputs() {
    let mut limits = options(1);
    assert!(matches!(
        parse_class_expression("((Person))", limits, resolve),
        Err(ParseError::DepthLimit { .. })
    ));
    limits.input_bytes = NonZeroUsize::new(5).unwrap();
    let mut called = false;
    assert!(matches!(
        parse_class_expression("Person", limits, |_, _| {
            called = true;
            None
        }),
        Err(ParseError::InputLimit { .. })
    ));
    assert!(!called);
    limits = options(16);
    limits.iri_bytes = NonZeroUsize::new(5).unwrap();
    assert!(matches!(
        parse_class_expression("Person", limits, resolve),
        Err(ParseError::IriLimit { .. })
    ));
}

#[test]
fn rejects_frame_and_unsupported_expression_syntax_without_partial_result() {
    for input in [
        "Class: Person",
        "hasChild some integer",
        "Person or",
        "(Person",
        "Person Doctor",
        "not not Person",
        "Class:Person",
    ] {
        assert!(
            parse_class_expression(input, options(16), |_, _| Some(iri("urn:any"))).is_err(),
            "{input}"
        );
    }
}

#[test]
fn colon_terminated_frame_keywords_do_not_reserve_the_bare_name() {
    assert_eq!(
        parse_class_expression("Import", options(16), |_, _| Some(iri("urn:test:Import"))).unwrap(),
        ClassExpression::named(iri("urn:test:Import"))
    );
    assert!(
        parse_class_expression("Import:Local", options(16), |_, _| Some(iri("urn:any"))).is_err()
    );
}

#[test]
fn standard_prefixes_cannot_be_rebound_by_the_editor() {
    let actual = parse_class_expression("owl:Thing", options(16), |name, role| {
        assert_eq!(role, NameRole::Class);
        let Name::Full(iri) = name else {
            panic!("OWL prefix must expand before resolution")
        };
        Some(iri.into())
    })
    .unwrap();
    assert_eq!(
        actual,
        ClassExpression::named(iri("http://www.w3.org/2002/07/owl#Thing"))
    );
    assert!(matches!(
        parse_class_expression("owl:Thing", options(16), |_, _| Some(iri("urn:shadow"))),
        Err(ParseError::ResolutionMismatch { offset: 0 })
    ));
}

#[test]
fn a_name_alone_is_read_like_a_name_in_brackets() {
    for name in ["Person", "Ärztin", "<urn:test:Nurse>"] {
        let alone = parse_class_expression(name, options(16), resolve);
        let grouped = parse_class_expression(&format!("({name})"), options(16), resolve);
        assert_eq!(alone.unwrap(), grouped.unwrap(), "{name}");
    }
    for word in ["not", "inverse", "some", "that", "Self", "integer"] {
        let alone = parse_class_expression(word, options(16), resolve).unwrap_err();
        let grouped = parse_class_expression(&format!("({word})"), options(16), resolve);
        assert_eq!(
            std::mem::discriminant(&alone),
            std::mem::discriminant(&grouped.unwrap_err()),
            "{word}: {alone}"
        );
    }
}
