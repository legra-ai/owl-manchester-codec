use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_manchester_codec::{
    Limits, Name, NameRole, RenderError, RenderLimits, parse_class_expression_with_scope,
    render_class_expression,
};
use owl_structural_model::{BlankNodeId, ClassExpression, Individual};

fn iri(value: &str) -> Iri<String> {
    Iri::parse_owned(value.to_owned()).unwrap()
}

fn limits() -> RenderLimits {
    RenderLimits {
        output_bytes: NonZeroUsize::new(2048).unwrap(),
        iri_bytes: NonZeroUsize::new(128).unwrap(),
        depth: 32,
    }
}

#[test]
fn object_expressions_round_trip_without_changing_grouping() {
    let scope = iri("urn:scope");
    for text in [
        "<urn:A> and (<urn:B> or <urn:C>)",
        "<urn:A> and (<urn:B> and <urn:C>)",
        "<urn:A> or (<urn:B> or <urn:C>)",
        "<urn:A> that <urn:p> some <urn:B> and not inverse <urn:q> Self",
        "not (not <urn:A>)",
        "inverse <urn:p> only (not <urn:A> or <urn:B>)",
        "<urn:p> some not <urn:A>",
        "<urn:p> exactly 99999999999999999999999999999999 (<urn:A> and <urn:B>)",
        "<urn:p> min 0 and <urn:p> max 2 <urn:B>",
        "<urn:p> value _:one or {<urn:a>, _:one, _:two}",
    ] {
        let parse = |source: &str| {
            parse_class_expression_with_scope(
                source,
                Limits {
                    input_bytes: limits().output_bytes,
                    iri_bytes: limits().iri_bytes,
                    depth: limits().depth,
                },
                &scope,
                |name, role| match (name, role) {
                    (Name::Full(value), role) if role != NameRole::DataProperty => {
                        Some(iri(value.as_str()))
                    }
                    _ => None,
                },
            )
            .unwrap()
        };
        let expression = parse(text);
        let rendered = render_class_expression(&expression, limits(), Some(&scope)).unwrap();
        assert_eq!(
            parse(&rendered),
            expression,
            "{text} rendered as {rendered}"
        );
    }
}

#[test]
fn rejects_out_of_scope_and_nonrepresentable_blank_node_labels() {
    let scope = iri("urn:scope");
    for (blank, error) in [
        (
            BlankNodeId::try_new(iri("urn:other"), "one".to_owned()).unwrap(),
            RenderError::BlankNodeScope,
        ),
        (
            BlankNodeId::try_new(scope.clone(), "[]0".to_owned()).unwrap(),
            RenderError::BlankNodeLabel,
        ),
    ] {
        let expression =
            ClassExpression::object_one_of(vec![Individual::anonymous(blank)]).unwrap();
        assert_eq!(
            render_class_expression(&expression, limits(), Some(&scope)),
            Err(error)
        );
    }
    let blank = BlankNodeId::try_new(scope, "one".to_owned()).unwrap();
    let expression = ClassExpression::object_one_of(vec![Individual::anonymous(blank)]).unwrap();
    assert_eq!(
        render_class_expression(&expression, limits(), None),
        Err(RenderError::BlankNodeScope)
    );
}

#[test]
fn bounds_rendered_bytes_iri_bytes_and_parser_nesting() {
    let expression = ClassExpression::named(iri("urn:é"));
    let mut cap = limits();
    cap.output_bytes = NonZeroUsize::new(8).unwrap();
    cap.iri_bytes = NonZeroUsize::new(6).unwrap();
    assert_eq!(
        render_class_expression(&expression, cap, None).unwrap(),
        "<urn:é>"
    );
    cap.output_bytes = NonZeroUsize::new(7).unwrap();
    assert_eq!(
        render_class_expression(&expression, cap, None),
        Err(RenderError::OutputLimit { limit: 7 })
    );
    cap.iri_bytes = NonZeroUsize::new(5).unwrap();
    assert_eq!(
        render_class_expression(&expression, cap, None),
        Err(RenderError::IriLimit { limit: 5 })
    );

    let nested = ClassExpression::object_complement_of(
        ClassExpression::object_union_of(vec![expression, ClassExpression::named(iri("urn:b"))])
            .unwrap(),
    );
    cap = limits();
    cap.depth = 2;
    assert!(render_class_expression(&nested, cap, None).is_ok());
    cap.depth = 1;
    assert_eq!(
        render_class_expression(&nested, cap, None),
        Err(RenderError::DepthLimit { limit: 1 })
    );
    cap.depth = Limits::MAX_DEPTH + 1;
    assert_eq!(
        render_class_expression(&nested, cap, None),
        Err(RenderError::InvalidDepth)
    );
}

#[test]
fn renders_data_value_restrictions() {
    let expression = ClassExpression::DataHasValue {
        property: iri("urn:p"),
        value: owl_structural_model::OwlLiteral::string("value"),
    };
    assert_eq!(
        render_class_expression(&expression, limits(), None).unwrap(),
        "<urn:p> value \"value\""
    );
}

#[test]
fn renders_unqualified_cardinality_at_zero_nesting_budget() {
    let expression = ClassExpression::object_min_cardinality(
        owl_structural_model::Cardinality::try_new("0").unwrap(),
        owl_structural_model::ObjectPropertyExpression::named(iri("urn:p")),
        None,
    );
    let mut cap = limits();
    cap.depth = 0;
    assert_eq!(
        render_class_expression(&expression, cap, None).unwrap(),
        "<urn:p> min 0"
    );
}

#[test]
fn a_depth_limit_says_what_to_change() {
    let message = |limit| RenderError::DepthLimit { limit }.to_string();
    assert_eq!(
        message(8),
        "expression has more than 8 nested levels; raise `RenderLimits::depth`, at most to 256, \
         or give a nested expression a name of its own"
    );
    // It cannot be raised any more.
    assert_eq!(
        message(Limits::MAX_DEPTH),
        "expression has more than 256 nested levels; give a nested expression a name of its own"
    );
}
