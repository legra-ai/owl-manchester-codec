use std::num::NonZeroUsize;

use owl_manchester_codec::{
    Name, NameRole, ParseError, parse_class_expression, parse_class_expression_with_scope,
};
use owl_structural_model::{BlankNodeId, ClassExpression, Individual, ObjectPropertyExpression};

use super::common::{iri, options, resolve};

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
            offset: 15,
            ..
        })
    ));
    assert!(matches!(
        parse_class_expression("{Doctor}", options(16), resolve),
        Err(ParseError::Unresolved {
            role: NameRole::NamedIndividual,
            offset: 1,
            ..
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
