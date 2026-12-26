//! Editor fields and structural values made to exhaust or confuse the parse
//! and render functions end in a typed error.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_manchester_codec::{
    DocumentPosition, Limits, Name, NameRole, ParseError, RenderError, RenderLimits,
    parse_class_expression, parse_class_expression_with_scope, parse_data_range,
    render_class_expression, render_data_range,
};
use owl_structural_model::{ClassExpression, DataRange};

fn size(value: usize) -> NonZeroUsize {
    NonZeroUsize::new(value).unwrap()
}

fn iri(text: &str) -> Iri<String> {
    Iri::parse_owned(text.to_owned()).unwrap()
}

fn limits() -> Limits {
    Limits {
        input_bytes: size(1 << 20),
        iri_bytes: size(1 << 16),
        depth: 32,
    }
}

fn render_limits() -> RenderLimits {
    RenderLimits {
        output_bytes: size(1 << 20),
        iri_bytes: size(1 << 16),
        depth: 32,
    }
}

/// `d` is a data property, and every other name has the role asked for.
fn resolve(name: Name<'_>, role: NameRole) -> Option<Iri<String>> {
    let iri = match name {
        Name::Short(name) => {
            Iri::parse_owned(format!("urn:e:{}", name.trim_start_matches(':'))).ok()?
        }
        Name::Full(full) => full.into(),
    };
    let data = iri.as_str() == "urn:e:d";
    match role {
        NameRole::ObjectProperty if data => None,
        NameRole::DataProperty if !data => None,
        _ => Some(iri),
    }
}

fn class(input: &str) -> Result<ClassExpression, ParseError> {
    parse_class_expression_with_scope(input, limits(), &iri("urn:scope"), resolve)
}

fn range(input: &str) -> Result<DataRange, ParseError> {
    parse_data_range(input, limits(), resolve)
}

const CLASS: &str = "not (A or é:C) and p some (B and p only C) or # comment\n\
    inverse p min 2 B and {i, _:j} and p Self and p value i or d some (D or not integer)\n\
    and d exactly 1 float and d value \"v \\\" \\\\\"@en or A that p max 3 and not p some <urn:x>";
const RANGE: &str = "integer[>= 1, < 9, length -1.0E3F] or {\"a\", \"b\"@nl, \"c\"^^D, 3}\n\
    and not (D or <urn:x>[pattern \"x\"])";

#[test]
fn nesting_is_limited() {
    for open in [
        "(",
        "not (",
        "p some ",
        "p some (",
        "inverse p only ",
        "d min 1 not (",
        "p max 1 ",
    ] {
        let input = open.repeat(100_000 / open.len());
        let error = class(&input).unwrap_err();
        assert!(matches!(
            error,
            ParseError::DepthLimit { limit: 32, .. }
                | ParseError::Syntax { .. }
                | ParseError::Unsupported { .. }
        ));
        assert!(error.offset().unwrap() <= 33 * open.len(), "{error}");
    }
    let input = "not (".repeat(20_000);
    let error = range(&input).unwrap_err();
    assert!(matches!(error, ParseError::DepthLimit { limit: 32, .. }));
    let over = Limits {
        depth: Limits::MAX_DEPTH + 1,
        ..limits()
    };
    let error = parse_class_expression("A", over, resolve).unwrap_err();
    assert!(matches!(error, ParseError::InvalidDepth));
    assert_eq!(error.offset(), None);
}

#[test]
fn input_and_its_expansion_are_limited() {
    let long = "A or ".repeat(1 << 18);
    assert!(matches!(
        class(&long),
        Err(ParseError::InputLimit { limit: 1_048_576 })
    ));
    // Two bytes that stand for sixty thousand.
    let namespace = format!("urn:{}", "n".repeat(60_000));
    let expand = |_: Name<'_>, role| (role != NameRole::DataProperty).then(|| iri(&namespace));
    let names = "A,".repeat(100_000);
    let input = format!("{{{names}A}}");
    let error = parse_class_expression(&input, limits(), expand).unwrap_err();
    let ParseError::ExpandedLimit { limit, offset } = error else {
        panic!("{error}");
    };
    assert_eq!((limit, offset), (64 << 20, 1 + 2 * ((64 << 20) / 60_260)));
    let input = format!("A{}", " or A".repeat(100_000));
    let error = parse_data_range(&input, limits(), expand).unwrap_err();
    assert!(matches!(error, ParseError::ExpandedLimit { .. }));
}

#[test]
fn an_error_has_an_offset() {
    let input = "A or\n (B and\n ;)";
    let offset = class(input).unwrap_err().offset().unwrap();
    assert_eq!(offset, input.find(';').unwrap());
    let place = DocumentPosition::START.after(&input.as_bytes()[..offset]);
    assert_eq!(place.line().get(), 3);
}

/// What was parsed renders within the limits and parses back.
fn check_class(input: &str) -> bool {
    match class(input) {
        Ok(expression) => {
            let scope = iri("urn:scope");
            match render_class_expression(&expression, render_limits(), Some(&scope)) {
                Ok(text) => match class(&text) {
                    Ok(again) => assert_eq!(again, expression, "{input}\n{text}"),
                    Err(error) => panic!("{error} in {text}"),
                },
                // Rendering may need one more group than the input had.
                Err(error) => assert!(matches!(error, RenderError::DepthLimit { .. }), "{error}"),
            }
            true
        }
        Err(error) => {
            let offset = error.offset().unwrap();
            assert!(input.is_char_boundary(offset), "{error} in {input}");
            false
        }
    }
}

fn check_range(input: &str) -> bool {
    match range(input) {
        Ok(range_read) => {
            let text = render_data_range(&range_read, render_limits()).unwrap();
            assert_eq!(range(&text).unwrap(), range_read, "{input}\n{text}");
            true
        }
        Err(error) => {
            let offset = error.offset().unwrap();
            assert!(input.is_char_boundary(offset), "{error} in {input}");
            false
        }
    }
}

#[test]
fn cut_off_and_mutated_input_never_panics() {
    const PIECES: [&str; 32] = [
        "(",
        ")",
        "{",
        "}",
        "[",
        "]",
        ",",
        "\"",
        "\\",
        "#",
        ":",
        "_:",
        "^^",
        "^",
        "@",
        "@en",
        ".",
        "-",
        "+",
        " ",
        "\n",
        "<",
        ">",
        "<=",
        "0",
        "1.5F",
        "é",
        "\u{0}",
        "\u{1f600}",
        " not ",
        " value ",
        " some ",
    ];
    assert!(check_class(CLASS) && check_range(RANGE));
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut below = |limit: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state % limit as u64).unwrap()
    };
    for (whole, check) in [
        (CLASS, check_class as fn(&str) -> bool),
        (RANGE, check_range),
    ] {
        for (end, _) in whole.char_indices() {
            check(&whole[..end]);
        }
        let mut read = 0;
        for _ in 0..20_000 {
            let mut input: Vec<char> = whole.chars().collect();
            for _ in 0..=below(3) {
                let at = below(input.len());
                match below(3) {
                    0 => drop(input.remove(at)),
                    1 => drop(input.splice(at..at, PIECES[below(PIECES.len())].chars())),
                    _ => {
                        let end = (at + below(30)).min(input.len());
                        let piece = input[at..end].to_vec();
                        let to = below(input.len());
                        drop(input.splice(to..to, piece));
                    }
                }
            }
            read += usize::from(check(&input.into_iter().collect::<String>()));
        }
        assert!((100..19_000).contains(&read), "{read}");
    }
}

#[test]
fn rendering_deep_or_large_values_is_limited() {
    let mut deep = ClassExpression::named(iri("urn:a"));
    for _ in 0..1000 {
        deep = ClassExpression::object_complement_of(deep);
    }
    let error = render_class_expression(&deep, render_limits(), None).unwrap_err();
    assert_eq!(error, RenderError::DepthLimit { limit: 32 });
    let mut deep = DataRange::datatype(iri("urn:a"));
    for _ in 0..1000 {
        deep = DataRange::data_complement_of(deep);
    }
    let error = render_data_range(&deep, render_limits()).unwrap_err();
    assert_eq!(error, RenderError::DepthLimit { limit: 32 });

    let large = vec![ClassExpression::named(iri("urn:a")); 200_000];
    let large = ClassExpression::object_union_of(large).unwrap();
    let error = render_class_expression(&large, render_limits(), None).unwrap_err();
    assert_eq!(error, RenderError::OutputLimit { limit: 1 << 20 });
    let long = ClassExpression::named(iri(&format!("urn:{}", "a".repeat(1 << 16))));
    let error = render_class_expression(&long, render_limits(), None).unwrap_err();
    assert_eq!(error, RenderError::IriLimit { limit: 1 << 16 });
}
