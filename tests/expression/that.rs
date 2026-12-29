use owl_manchester_codec::{NameRole, ParseError, parse_class_expression};
use owl_structural_model::{ClassExpression, ObjectPropertyExpression};

use super::common::{iri, options, resolve};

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
            offset: 0,
            ..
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
