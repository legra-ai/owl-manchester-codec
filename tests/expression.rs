use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_manchester_codec::{Limits, Name, NameRole, ParseError, parse_class_expression};
use owl_structural_model::{ClassExpression, ObjectPropertyExpression};

fn iri(value: &str) -> Iri<String> {
    Iri::parse_owned(value.to_owned()).unwrap()
}

fn options(depth: usize) -> Limits {
    Limits {
        input_bytes: NonZeroUsize::new(512).unwrap(),
        iri_bytes: NonZeroUsize::new(128).unwrap(),
        depth,
    }
}

fn resolve(name: Name<'_>, role: NameRole) -> Option<Iri<String>> {
    match (name, role) {
        (Name::Full(iri), _) => Some(iri.into()),
        (Name::Short("hasChild" | "ex:hasChild"), NameRole::ObjectProperty) => {
            Some(iri("urn:test:hasChild"))
        }
        (Name::Short(name @ ("Person" | "Doctor" | "Nurse" | "Ärztin")), NameRole::Class) => {
            Some(iri(&format!("urn:test:{name}")))
        }
        _ => None,
    }
}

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
        Err(ParseError::Unresolved {
            role: NameRole::ObjectProperty,
            offset: 0
        })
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
        "Person that hasChild some Doctor",
        "hasChild min 2",
        "hasChild some integer",
        "Person or",
        "(Person",
        "Person Doctor",
        "not not Person",
        "and:Person",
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
