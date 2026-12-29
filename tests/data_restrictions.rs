use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_manchester_codec::{
    Limits, Name, NameRole, ParseError, RenderError, RenderLimits, parse_class_expression,
    render_class_expression,
};
use owl_structural_model::{
    BuiltInEntity, ClassExpression, ClassExpressionKind, DataRange, OperandList, OwlDatatype,
};

fn iri(value: &str) -> Iri<String> {
    Iri::parse_owned(value.to_owned()).unwrap()
}

fn limits(depth: usize) -> Limits {
    Limits {
        input_bytes: NonZeroUsize::new(1024).unwrap(),
        iri_bytes: NonZeroUsize::new(128).unwrap(),
        depth,
    }
}

fn output_limits(depth: usize) -> RenderLimits {
    RenderLimits {
        output_bytes: limits(depth).input_bytes,
        iri_bytes: limits(depth).iri_bytes,
        depth,
    }
}

fn resolve(name: Name<'_>, role: NameRole) -> Option<Iri<String>> {
    match (name, role) {
        (Name::Short("measure"), NameRole::DataProperty) => Some(iri("urn:measure")),
        (Name::Short("relates"), NameRole::ObjectProperty) => Some(iri("urn:relates")),
        (Name::Short("C"), NameRole::Class) => Some(iri("urn:C")),
        (Name::Full(value), NameRole::Datatype) => Some(iri(value.as_str())),
        (Name::Full(value), NameRole::DataProperty) if value.as_str() == "urn:measure" => {
            Some(iri(value.as_str()))
        }
        (Name::Full(value), NameRole::ObjectProperty) if value.as_str() == "urn:relates" => {
            Some(iri(value.as_str()))
        }
        (Name::Full(value), NameRole::Class) if value.as_str() == "urn:C" => {
            Some(iri(value.as_str()))
        }
        _ => None,
    }
}

#[test]
fn maps_data_restriction_operators_and_unqualified_cardinality() {
    let expression = parse_class_expression(
        "measure some integer[>= 1] and relates only C",
        limits(4),
        resolve,
    )
    .unwrap();
    let ClassExpression::ObjectIntersectionOf(operands) = expression else {
        panic!("expected outer conjunction");
    };
    assert!(
        matches!(&operands[0], ClassExpression::DataSomeValuesFrom { properties, range: DataRange::DatatypeRestriction { .. } } if properties.as_slice() == [iri("urn:measure")])
    );
    assert!(matches!(
        &operands[1],
        ClassExpression::ObjectAllValuesFrom { .. }
    ));
    let expression = parse_class_expression("measure min 0", limits(0), resolve).unwrap();
    let ClassExpression::DataMinCardinality {
        cardinality,
        property,
        range,
    } = &expression
    else {
        panic!("expected data minimum cardinality");
    };
    assert_eq!(cardinality.as_str(), "0");
    assert_eq!(property.as_str(), "urn:measure");
    assert_eq!(
        *range,
        DataRange::datatype(iri(BuiltInEntity::Literal.as_str()))
    );
    assert_eq!(
        render_class_expression(&expression, output_limits(0), None).unwrap(),
        "<urn:measure> min 0"
    );
}

#[test]
fn round_trips_all_data_restrictions_in_class_grammar() {
    use ClassExpressionKind::*;
    for (source, kind) in [
        (
            "C that measure some integer and not measure value \"a\"@en",
            ObjectIntersectionOf,
        ),
        (
            "measure only (string or not {1, 2}) or relates some C",
            ObjectUnionOf,
        ),
        ("measure only string", DataAllValuesFrom),
        ("measure value 12.5f", DataHasValue),
        ("measure min 1 not string", DataMinCardinality),
        (
            "measure max 2 (string and { \"a\", \"b\" })",
            DataMaxCardinality,
        ),
        (
            "measure exactly 9999999999999999999999999 integer",
            DataExactCardinality,
        ),
        ("relates some (measure only string)", ObjectSomeValuesFrom),
    ] {
        let expression = parse_class_expression(source, limits(32), resolve).unwrap();
        assert_eq!(expression.kind(), kind, "{source}");
        let rendered = render_class_expression(&expression, output_limits(32), None).unwrap();
        assert_eq!(
            parse_class_expression(&rendered, limits(32), resolve).unwrap(),
            expression,
            "{source}: {rendered}"
        );
    }
}

#[test]
fn requires_one_declared_property_role_and_never_retries_with_other_grammar() {
    assert!(matches!(
        parse_class_expression("ambiguous some C", limits(4), |_, role| {
            matches!(role, NameRole::DataProperty | NameRole::ObjectProperty)
                .then(|| iri("urn:ambiguous"))
        }),
        Err(ParseError::AmbiguousProperty { offset: 0, .. })
    ));
    assert!(matches!(
        parse_class_expression("unknown some C", limits(4), resolve),
        Err(ParseError::UnresolvedProperty { offset: 0, .. })
    ));
    for source in [
        "measure Self",
        "inverse measure some C",
        "measure value C",
        "relates value \"x\"",
        "measure only string or integer",
        "measure some (integer",
    ] {
        assert!(
            parse_class_expression(source, limits(4), resolve).is_err(),
            "{source}"
        );
    }
    assert!(matches!(
        parse_class_expression("<urn:measure> some integer", limits(4), |name, role| {
            if role == NameRole::ObjectProperty {
                Some(iri("urn:changed"))
            } else {
                resolve(name, role)
            }
        }),
        Err(ParseError::ResolutionMismatch { offset: 0 })
    ));
}

#[test]
fn checks_data_filler_depth_and_refuses_multi_property_rendering() {
    assert!(matches!(
        parse_class_expression("measure some (integer or string)", limits(1), resolve),
        Err(ParseError::DepthLimit { limit: 1, .. })
    ));
    let range = DataRange::datatype(iri(OwlDatatype::String.as_str()));
    let expression = ClassExpression::DataAllValuesFrom {
        properties: OperandList::try_new(vec![iri("urn:measure"), iri("urn:other")]).unwrap(),
        range,
    };
    assert_eq!(
        render_class_expression(&expression, output_limits(32), None),
        Err(RenderError::Unsupported)
    );
}

#[test]
fn refuses_to_render_an_nary_datatype_and_reads_cardinality_ranges_as_unary() {
    let arity = owl_structural_model::DataArity::try_new(2).unwrap();
    let pair = DataRange::nary_datatype(iri("urn:pair"), arity).unwrap();
    let expression = ClassExpression::data_some_values_from(
        vec![iri("urn:measure"), iri("urn:other")],
        pair.clone(),
    )
    .unwrap();
    assert_eq!(
        render_class_expression(&expression, output_limits(32), None),
        Err(RenderError::Unsupported)
    );
    let complement = ClassExpression::data_all_values_from(
        vec![iri("urn:measure"), iri("urn:other")],
        DataRange::data_complement_of(pair),
    )
    .unwrap();
    assert_eq!(
        render_class_expression(&complement, output_limits(32), None),
        Err(RenderError::Unsupported)
    );

    let parsed = parse_class_expression("measure max 2 integer", limits(8), resolve);
    let expected = ClassExpression::data_max_cardinality(
        owl_structural_model::Cardinality::from(2),
        iri("urn:measure"),
        Some(owl_structural_model::UnaryDataRange::datatype(iri(
            OwlDatatype::Integer.as_str(),
        ))),
    );
    assert_eq!(parsed.unwrap(), expected);
}
