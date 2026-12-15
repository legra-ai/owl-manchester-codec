use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_manchester_codec::{
    Limits, Name, NameRole, ParseError, parse_class_expression, parse_class_expression_with_scope,
};
use owl_structural_model::{
    BlankNodeId, Cardinality, ClassExpression, Individual, ObjectPropertyExpression,
};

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

#[test]
fn reads_object_cardinalities_with_and_without_a_class_filler() {
    // OWL 2 Manchester Syntax, Second Edition §§2.1 and 2.4.
    let named = ObjectPropertyExpression::named(iri("urn:test:hasChild"));
    let inverse = ObjectPropertyExpression::inverse_of(iri("urn:test:hasChild"));
    let doctor = ClassExpression::named(iri("urn:test:Doctor"));
    let nurse = ClassExpression::named(iri("urn:test:Nurse"));
    let cases = [
        (
            "hasChild min 0",
            ClassExpression::object_min_cardinality(0.into(), named.clone(), None),
        ),
        (
            "inverse hasChild max 3 Doctor",
            ClassExpression::object_max_cardinality(3.into(), inverse, Some(doctor.clone())),
        ),
        (
            "hasChild exactly 2 (Doctor or Nurse)",
            ClassExpression::object_exact_cardinality(
                2.into(),
                named,
                Some(ClassExpression::object_union_of(vec![doctor, nurse]).unwrap()),
            ),
        ),
    ];
    for (input, expected) in cases {
        assert_eq!(
            parse_class_expression(input, options(16), resolve).unwrap(),
            expected,
            "{input}"
        );
    }
}

#[test]
fn preserves_unbounded_cardinality_and_boolean_binding() {
    let digits = "184467440737095516160000";
    let input = format!("hasChild min {digits} and Nurse or not inverse hasChild Self");
    let property = ObjectPropertyExpression::named(iri("urn:test:hasChild"));
    let expected = ClassExpression::object_union_of(vec![
        ClassExpression::object_intersection_of(vec![
            ClassExpression::object_min_cardinality(
                Cardinality::try_new(digits).unwrap(),
                property,
                None,
            ),
            ClassExpression::named(iri("urn:test:Nurse")),
        ])
        .unwrap(),
        ClassExpression::object_complement_of(ClassExpression::object_has_self(
            ObjectPropertyExpression::inverse_of(iri("urn:test:hasChild")),
        )),
    ])
    .unwrap();
    assert_eq!(
        parse_class_expression(&input, options(16), resolve).unwrap(),
        expected
    );
}

#[test]
fn preserves_filler_depth_and_resolver_roles() {
    assert!(parse_class_expression("hasChild max 2", options(0), resolve).is_ok());
    let grouped = parse_class_expression("(hasChild max 2)", options(1), resolve).unwrap();
    assert_eq!(
        grouped,
        ClassExpression::object_max_cardinality(
            2.into(),
            ObjectPropertyExpression::named(iri("urn:test:hasChild")),
            Some(ClassExpression::named(iri(
                "http://www.w3.org/2002/07/owl#Thing"
            ))),
        )
    );
    assert!(matches!(
        parse_class_expression("hasChild max 2 Doctor", options(0), resolve),
        Err(ParseError::DepthLimit {
            limit: 0,
            offset: 15
        })
    ));
    assert!(matches!(
        parse_class_expression("Person max 2", options(16), resolve),
        Err(ParseError::Unresolved {
            role: NameRole::ObjectProperty,
            offset: 0
        })
    ));
    assert!(matches!(
        parse_class_expression("hasChild min 3 hasChild", options(16), resolve),
        Err(ParseError::Unresolved {
            role: NameRole::Class,
            offset: 15
        })
    ));
}

#[test]
fn rejects_non_manchester_cardinality_spellings_at_the_count() {
    for input in [
        "hasChild min",
        "hasChild min +1",
        "hasChild min -1",
        "hasChild min 01",
        "hasChild min 00",
        "hasChild min 3.0",
        "hasChild min ٢",
        "hasChild min 3Doctor",
    ] {
        let offset = input.find("min").unwrap() + "min".len();
        let offset = if input.len() == offset {
            offset
        } else {
            offset + 1
        };
        assert!(
            matches!(
                parse_class_expression(input, options(16), resolve),
                Err(ParseError::Syntax { expected: "nonnegative integer", offset: at }) if at == offset
            ),
            "{input}"
        );
    }
    assert!(parse_class_expression("hasChild Self Doctor", options(16), resolve).is_err());
}

#[test]
fn that_joins_a_named_class_with_positive_and_negated_restrictions() {
    // Manchester Syntax Second Edition §2.4, special conjunction production.
    let expression = parse_class_expression(
        "Person that hasChild Self and not inverse hasChild only Doctor or Nurse",
        options(16),
        resolve,
    )
    .unwrap();
    let class = ClassExpression::named(iri("urn:test:Person"));
    let property = ObjectPropertyExpression::named(iri("urn:test:hasChild"));
    let inverse = ObjectPropertyExpression::inverse_of(iri("urn:test:hasChild"));
    let doctor = ClassExpression::named(iri("urn:test:Doctor"));
    let restricted = ClassExpression::object_intersection_of(vec![
        class,
        ClassExpression::object_has_self(property),
        ClassExpression::object_complement_of(ClassExpression::object_all_values_from(
            inverse, doctor,
        )),
    ])
    .unwrap();
    let expected = ClassExpression::object_union_of(vec![
        restricted,
        ClassExpression::named(iri("urn:test:Nurse")),
    ])
    .unwrap();
    assert_eq!(expression, expected);
}

#[test]
fn that_can_start_a_new_grouped_conjunction() {
    let expression = parse_class_expression(
        "hasChild some (<urn:test:Person> that hasChild min 2)",
        options(16),
        resolve,
    )
    .unwrap();

    let property = ObjectPropertyExpression::named(iri("urn:test:hasChild"));
    let inside = ClassExpression::object_intersection_of(vec![
        ClassExpression::named(iri("urn:test:Person")),
        ClassExpression::object_min_cardinality(2.into(), property.clone(), None),
    ])
    .unwrap();
    assert_eq!(
        expression,
        ClassExpression::object_some_values_from(property, inside)
    );
}

#[test]
fn that_requires_a_class_head_and_restrictions_for_each_conjunct() {
    assert!(matches!(
        parse_class_expression("hasChild that hasChild Self", options(16), resolve),
        Err(ParseError::Unresolved {
            role: NameRole::Class,
            offset: 0
        })
    ));
    for input in [
        "Person that",
        "Person that Doctor",
        "Person that hasChild Self and Nurse",
        "Person that (hasChild Self)",
        "Person that not not hasChild Self",
        "not Person that hasChild Self",
        "Doctor and Person that hasChild Self",
        "hasChild some Person that hasChild Self",
    ] {
        assert!(
            parse_class_expression(input, options(16), resolve).is_err(),
            "{input}"
        );
    }
}

#[test]
fn negated_that_restriction_consumes_the_same_depth_budget_as_not() {
    let simple = parse_class_expression("Person that hasChild Self", options(0), resolve);
    assert!(simple.is_ok());
    assert!(matches!(
        parse_class_expression("Person that not hasChild Self", options(0), resolve),
        Err(ParseError::DepthLimit {
            limit: 0,
            offset: 12
        })
    ));
}

#[test]
fn parses_named_values_on_named_and_inverse_properties() {
    // Manchester Syntax Second Edition §2.4: objectPropertyExpression 'value' individual.
    let named = parse_class_expression("hasChild value <urn:Alice>", options(16), resolve).unwrap();
    let inverse =
        parse_class_expression("inverse hasChild value <urn:Bob>", options(16), resolve).unwrap();
    assert_eq!(
        named,
        ClassExpression::object_has_value(
            ObjectPropertyExpression::named(iri("urn:test:hasChild")),
            Individual::named(iri("urn:Alice")),
        )
    );
    assert_eq!(
        inverse,
        ClassExpression::object_has_value(
            ObjectPropertyExpression::inverse_of(iri("urn:test:hasChild")),
            Individual::named(iri("urn:Bob")),
        )
    );
}

#[test]
fn parses_enumerations_inside_boolean_and_restriction_forms() {
    let text = "Person that hasChild some {<urn:Alice>, <urn:Bob>} and hasChild value <urn:Alice> or {<urn:C>}";
    let property = ObjectPropertyExpression::named(iri("urn:test:hasChild"));
    let alice = Individual::named(iri("urn:Alice"));
    let bob = Individual::named(iri("urn:Bob"));
    let enumeration = ClassExpression::object_one_of(vec![alice.clone(), bob]).unwrap();
    let conjunction = ClassExpression::object_intersection_of(vec![
        ClassExpression::named(iri("urn:test:Person")),
        ClassExpression::object_some_values_from(property.clone(), enumeration),
        ClassExpression::object_has_value(property, alice),
    ])
    .unwrap();
    let single = ClassExpression::object_one_of(vec![Individual::named(iri("urn:C"))]).unwrap();
    let expected = ClassExpression::object_union_of(vec![conjunction, single]).unwrap();

    assert_eq!(
        parse_class_expression(text, options(16), resolve).unwrap(),
        expected
    );
}

#[test]
fn rejects_invalid_enumerations_and_anonymous_individuals_explicitly() {
    for input in [
        "{}",
        "{<urn:A>,}",
        "{<urn:A> <urn:B>}",
        "{<urn:A>",
        "hasChild value",
        "hasChild value (<urn:A>)",
    ] {
        assert!(
            parse_class_expression(input, options(16), resolve).is_err(),
            "{input}"
        );
    }
    assert!(matches!(
        parse_class_expression("{_:local}", options(16), resolve),
        Err(ParseError::Unsupported { offset: 1 })
    ));
    assert!(matches!(
        parse_class_expression("hasChild value _:local", options(16), resolve),
        Err(ParseError::Unsupported { offset: 15 })
    ));
}

#[test]
fn individual_use_does_not_accept_a_class_only_name() {
    assert!(matches!(
        parse_class_expression("hasChild value Doctor", options(16), resolve),
        Err(ParseError::Unresolved {
            role: NameRole::NamedIndividual,
            offset: 15
        })
    ));
    assert!(matches!(
        parse_class_expression("{Doctor}", options(16), resolve),
        Err(ParseError::Unresolved {
            role: NameRole::NamedIndividual,
            offset: 1
        })
    ));
    let actual = parse_class_expression("{ex:Alice}", options(16), |name, role| {
        assert_eq!(role, NameRole::NamedIndividual);
        assert!(matches!(name, Name::Short("ex:Alice")));
        Some(iri("urn:Alice"))
    })
    .unwrap();
    assert_eq!(
        actual,
        ClassExpression::object_one_of(vec![Individual::named(iri("urn:Alice"))]).unwrap()
    );
}

#[test]
fn shares_anonymous_individuals_across_fields_in_the_same_scope() {
    let first_scope = iri("urn:document:one");
    let second_scope = iri("urn:document:two");
    let label = "7ä.name";
    let field = "hasChild value _:7ä.name";
    let expression =
        parse_class_expression_with_scope(field, options(16), &first_scope, resolve).unwrap();
    let enumeration = parse_class_expression_with_scope(
        "{<urn:Alice>, _:7ä.name}",
        options(16),
        &first_scope,
        resolve,
    )
    .unwrap();
    let individual =
        Individual::anonymous(BlankNodeId::try_new(first_scope.clone(), label.to_owned()).unwrap());
    assert_eq!(
        expression,
        ClassExpression::object_has_value(
            ObjectPropertyExpression::named(iri("urn:test:hasChild")),
            individual.clone()
        )
    );
    assert_eq!(
        enumeration,
        ClassExpression::object_one_of(vec![Individual::named(iri("urn:Alice")), individual])
            .unwrap()
    );
    let other_expression =
        parse_class_expression_with_scope(field, options(16), &second_scope, resolve).unwrap();
    assert_ne!(expression, other_expression);
}

#[test]
fn validates_blank_node_labels_without_calling_the_named_resolver() {
    // Manchester Syntax §2.1 references the SPARQL 1.0 BLANK_NODE_LABEL production.
    let scope = iri("urn:document");
    for input in ["{_:}", "{_:-start}", "{_:last.}", "{_:a:b}", "{_:a%20b}"] {
        assert!(
            matches!(
                parse_class_expression_with_scope(input, options(16), &scope, |_, _| panic!(
                    "anonymous individual reached name resolution"
                )),
                Err(ParseError::Syntax {
                    expected: "anonymous individual label",
                    offset: 1
                })
            ),
            "{input}"
        );
    }
    assert!(
        parse_class_expression_with_scope("{_:ok}", options(16), &scope, |_, _| panic!(
            "anonymous individual reached name resolution"
        ))
        .is_ok()
    );
}

#[test]
fn checks_the_scope_byte_limit_before_constructing_a_blank_node() {
    let scope = iri("urn:document");
    let mut limits = options(16);
    limits.iri_bytes = NonZeroUsize::new(8).unwrap();
    assert!(matches!(
        parse_class_expression_with_scope("{_:label}", limits, &scope, resolve),
        Err(ParseError::IriLimit {
            limit: 8,
            offset: 1
        })
    ));
}
