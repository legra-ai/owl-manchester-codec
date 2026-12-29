use owl_manchester_codec::{NameRole, ParseError, parse_class_expression};
use owl_structural_model::{Cardinality, ClassExpression, ObjectPropertyExpression};

use super::common::{iri, options, resolve};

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
        Err(ParseError::UnresolvedProperty { offset: 0, .. })
    ));
    assert!(matches!(
        parse_class_expression("hasChild min 3 hasChild", options(16), resolve),
        Err(ParseError::Unresolved {
            role: NameRole::Class,
            offset: 15,
            ..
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
