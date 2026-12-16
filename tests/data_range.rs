use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_manchester_codec::{Limits, Name, NameRole, ParseError, parse_data_range};
use owl_structural_model::{DataRange, OwlDatatype};

fn limits(depth: usize) -> Limits {
    Limits {
        input_bytes: NonZeroUsize::new(256).unwrap(),
        iri_bytes: NonZeroUsize::new(128).unwrap(),
        depth,
    }
}

fn iri(value: &str) -> Iri<String> {
    Iri::parse_owned(value.to_owned()).unwrap()
}

fn resolve(name: Name<'_>, role: NameRole) -> Option<Iri<String>> {
    assert_eq!(role, NameRole::Datatype);
    match name {
        Name::Full(value) => Some(iri(value.as_str())),
        Name::Short("ex:Custom") => Some(iri("urn:datatype")),
        Name::Short(_) => None,
    }
}

fn datatype(value: OwlDatatype) -> DataRange {
    DataRange::datatype(iri(value.as_str()))
}

#[test]
fn matches_the_manchester_data_range_precedence() {
    let expected = DataRange::data_union_of(vec![
        datatype(OwlDatatype::Integer),
        DataRange::data_intersection_of(vec![
            datatype(OwlDatatype::Decimal),
            DataRange::data_complement_of(
                DataRange::data_union_of(vec![
                    datatype(OwlDatatype::Float),
                    datatype(OwlDatatype::String),
                ])
                .unwrap(),
            ),
        ])
        .unwrap(),
    ])
    .unwrap();
    assert_eq!(
        parse_data_range(
            "integer or decimal and not (float or string)",
            limits(2),
            resolve
        )
        .unwrap(),
        expected
    );
    assert_eq!(
        parse_data_range("ex:Custom and <urn:datatype>", limits(0), resolve).unwrap(),
        DataRange::data_intersection_of(vec![
            DataRange::datatype(iri("urn:datatype")),
            DataRange::datatype(iri("urn:datatype")),
        ])
        .unwrap()
    );
}

#[test]
fn resolves_fixed_datatypes_without_allowing_rebinding() {
    assert_eq!(
        parse_data_range("xsd:string", limits(0), resolve).unwrap(),
        datatype(OwlDatatype::String)
    );
    for source in [
        "integer",
        "xsd:integer",
        "<http://www.w3.org/2001/XMLSchema#integer>",
    ] {
        assert!(matches!(
            parse_data_range(source, limits(0), |_, _| Some(iri("urn:changed"))),
            Err(ParseError::ResolutionMismatch { offset: 0 })
        ));
    }
    assert!(matches!(
        parse_data_range("ex:Unknown", limits(0), resolve),
        Err(ParseError::Unresolved {
            role: NameRole::Datatype,
            offset: 0
        })
    ));
}

#[test]
fn refuses_wrong_grammar_and_unimplemented_forms() {
    for source in [
        "",
        "integer or",
        "not not integer",
        "(decimal",
        "integer string",
        "integer some decimal",
    ] {
        assert!(
            matches!(
                parse_data_range(source, limits(8), resolve),
                Err(ParseError::Syntax { .. })
            ),
            "{source}"
        );
    }
    for source in ["integer[>= 1]", "{1, 2}", "{\"article\"}"] {
        assert!(
            matches!(
                parse_data_range(source, limits(8), resolve),
                Err(ParseError::Unsupported { .. })
            ),
            "{source}"
        );
    }
}

#[test]
fn reuses_input_resolved_iri_and_nesting_limits() {
    assert!(matches!(
        parse_data_range("not (integer)", limits(1), resolve),
        Err(ParseError::DepthLimit {
            limit: 1,
            offset: 4
        })
    ));
    let mut cap = limits(0);
    cap.iri_bytes = NonZeroUsize::new(10).unwrap();
    assert!(matches!(
        parse_data_range("integer", cap, resolve),
        Err(ParseError::IriLimit {
            limit: 10,
            offset: 0
        })
    ));
    cap.input_bytes = NonZeroUsize::new(4).unwrap();
    assert!(matches!(
        parse_data_range("integer", cap, resolve),
        Err(ParseError::InputLimit { limit: 4 })
    ));
}

#[test]
fn renders_data_ranges_without_flattening_grouped_operands() {
    use owl_manchester_codec::{RenderError, RenderLimits, render_data_range};

    let range = parse_data_range(
        "not (not integer) or (float or decimal) and ex:Custom",
        limits(32),
        resolve,
    )
    .unwrap();
    let mut cap = RenderLimits {
        output_bytes: limits(32).input_bytes,
        iri_bytes: limits(32).iri_bytes,
        depth: 3,
    };
    let output = render_data_range(&range, cap).unwrap();
    assert_eq!(
        parse_data_range(&output, limits(3), resolve).unwrap(),
        range
    );

    cap.depth = 2;
    assert_eq!(
        render_data_range(&range, cap),
        Err(RenderError::DepthLimit { limit: 2 })
    );
    cap.depth = 3;
    cap.output_bytes = NonZeroUsize::new(output.len() - 1).unwrap();
    assert_eq!(
        render_data_range(&range, cap),
        Err(RenderError::OutputLimit {
            limit: output.len() - 1
        })
    );
    let literal_values =
        DataRange::data_one_of(vec![owl_structural_model::OwlLiteral::string("value")]).unwrap();
    assert_eq!(
        render_data_range(&literal_values, cap),
        Err(RenderError::Unsupported)
    );
}
