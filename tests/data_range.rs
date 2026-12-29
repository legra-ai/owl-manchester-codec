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
            offset: 0,
            ..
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
        DataRange::data_one_of(vec![owl_structural_model::OwlLiteral::directional(
            "value",
            rdf_structural_model::LanguageTag::try_new("en".to_owned()).unwrap(),
            rdf_structural_model::BaseDirection::Ltr,
        )])
        .unwrap();
    assert_eq!(
        render_data_range(&literal_values, cap),
        Err(RenderError::Unsupported)
    );
}

#[test]
fn preserves_all_manchester_literal_forms_in_data_enumerations() {
    use owl_manchester_codec::{RenderLimits, render_data_range};

    let text = r##"{ "a\"# } still quoted\\", "colour"@en-GB, "opaque"^^ex:Custom,
        "lexical only" ^^ integer, +001, -12.50, -.5E+2f, 8F }"##;
    let range = parse_data_range(text, limits(0), resolve).unwrap();
    let DataRange::DataOneOf(values) = &range else {
        panic!("expected data enumeration");
    };
    let actual: Vec<_> = values
        .iter()
        .map(|value| (value.lexical(), value.metadata().datatype().as_str()))
        .collect();
    assert_eq!(
        actual,
        [
            ("a\"# } still quoted\\", OwlDatatype::String.as_str()),
            (
                "colour",
                "http://www.w3.org/1999/02/22-rdf-syntax-ns#langString"
            ),
            ("opaque", "urn:datatype"),
            ("lexical only", OwlDatatype::Integer.as_str()),
            ("+001", OwlDatatype::Integer.as_str()),
            ("-12.50", OwlDatatype::Decimal.as_str()),
            ("-.5E+2", OwlDatatype::Float.as_str()),
            ("8", OwlDatatype::Float.as_str()),
        ]
    );
    let rendered = render_data_range(
        &range,
        RenderLimits {
            output_bytes: NonZeroUsize::new(1024).unwrap(),
            iri_bytes: limits(0).iri_bytes,
            depth: 0,
        },
    )
    .unwrap();
    let mut parse_limit = limits(0);
    parse_limit.input_bytes = NonZeroUsize::new(1024).unwrap();
    assert_eq!(
        parse_data_range(&rendered, parse_limit, resolve).unwrap(),
        range
    );
    assert!(rendered.contains(r#""colour"@en-GB"#));
}

#[test]
fn rejects_malformed_literals_before_exposing_a_range() {
    for source in [
        "{}",
        "{1,}",
        "{1 2}",
        "{1.}",
        "{1e4}",
        "{1.e4f}",
        "{1e+f}",
        "{-f}",
        r#"{"bad\n"}"#,
        r#"{"unterminated}"#,
        r#"{"hi"@en--rtl}"#,
        r#"{"hi"^^}"#,
        r#"{"hi"^^rdf:langString}"#,
    ] {
        assert!(
            matches!(
                parse_data_range(source, limits(8), resolve),
                Err(ParseError::Syntax { .. } | ParseError::StringEscape { .. })
            ),
            "{source}"
        );
    }
}

#[test]
fn preserves_the_w3c_bound_and_named_facet_mappings() {
    use owl_manchester_codec::{RenderLimits, render_data_range};
    use owl_structural_model::ConstrainingFacet::*;

    let mut parse_limit = limits(4);
    parse_limit.input_bytes = NonZeroUsize::new(1024).unwrap();
    for (source, datatype_iri, facets) in [
        (
            "integer[>=-1, < +99, > 0, <= +001]",
            OwlDatatype::Integer.as_str(),
            vec![
                (MinInclusive, "-1"),
                (MaxExclusive, "+99"),
                (MinExclusive, "0"),
                (MaxInclusive, "+001"),
            ],
        ),
        (
            r#"string[length 2, minLength 1, maxLength 5, pattern "a\"b"]"#,
            OwlDatatype::String.as_str(),
            vec![
                (Length, "2"),
                (MinLength, "1"),
                (MaxLength, "5"),
                (Pattern, "a\"b"),
            ],
        ),
        (
            r#"rdf:PlainLiteral[langRange "en-*"]"#,
            OwlDatatype::PlainLiteral.as_str(),
            vec![(LangRange, "en-*")],
        ),
    ] {
        let data = parse_data_range(source, parse_limit, resolve).unwrap();
        let DataRange::DatatypeRestriction {
            datatype,
            restrictions,
        } = &data
        else {
            panic!("expected datatype restriction");
        };
        assert_eq!(datatype.as_str(), datatype_iri);
        let pairs: Vec<_> = restrictions
            .iter()
            .map(|restriction| (restriction.facet().as_str(), restriction.value().lexical()))
            .collect();
        assert_eq!(
            pairs,
            facets
                .into_iter()
                .map(|(facet, value)| (facet.as_str(), value))
                .collect::<Vec<_>>()
        );
        let rendered = render_data_range(
            &data,
            RenderLimits {
                output_bytes: parse_limit.input_bytes,
                iri_bytes: parse_limit.iri_bytes,
                depth: 0,
            },
        )
        .unwrap();
        assert_eq!(
            parse_data_range(&rendered, parse_limit, resolve).unwrap(),
            data
        );
    }
}

#[test]
fn datatype_facets_can_be_grouped_with_other_data_ranges() {
    let range = parse_data_range(
        "not (integer[>= 10] and {0, 1}) or string",
        limits(2),
        resolve,
    )
    .unwrap();
    let DataRange::DataUnionOf(operands) = range else {
        panic!("expected union");
    };
    let DataRange::DataComplementOf(inner) = &operands[0] else {
        panic!("expected complemented conjunction");
    };
    let DataRange::DataIntersectionOf(conjunction) = inner.as_ref() else {
        panic!("expected conjunction");
    };
    assert!(matches!(
        conjunction[0],
        DataRange::DatatypeRestriction { .. }
    ));
}

#[test]
fn fails_closed_on_invalid_facet_syntax_and_unrepresentable_facet_iris() {
    use owl_manchester_codec::{RenderError, RenderLimits, render_data_range};
    use owl_structural_model::{FacetRestriction, OwlLiteral};
    for source in [
        "integer[]",
        "integer[<=]",
        "integer[< 1,]",
        "integer[>= 1",
        "integer[< 1 > 0]",
        "integer[=< 1]",
        "integer[xsd:minInclusive 1]",
        "integer[totalDigits 1]",
        "integer[< ex:A]",
        "integer[>= 1][<= 2]",
    ] {
        assert!(
            parse_data_range(source, limits(4), resolve).is_err(),
            "{source}"
        );
    }
    let data = DataRange::datatype_restriction(
        iri(OwlDatatype::Integer.as_str()),
        vec![FacetRestriction::new(
            iri("urn:unrepresentable"),
            OwlLiteral::string("value"),
        )],
    )
    .unwrap();
    assert_eq!(
        render_data_range(
            &data,
            RenderLimits {
                output_bytes: limits(0).input_bytes,
                iri_bytes: limits(0).iri_bytes,
                depth: 0,
            }
        ),
        Err(RenderError::Unsupported)
    );
}
