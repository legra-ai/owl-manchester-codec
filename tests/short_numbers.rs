//! Numbers without quotes: only if they read back as the same literal.

mod outcome;

use outcome::{iri, size};
use owl_manchester_codec::{
    DocumentEvent, DocumentLimits, Limits, ManchesterReader, ManchesterWriter, NameRole,
    RenderLimits,
};
use owl_structural_model::{Annotation, AnnotationValue, OntologyId, OwlLiteral};

const HEAD: &str = "Prefix: ex: <http://example.org/>\nPrefix: xsd: <http://www.w3.org/2001/XMLSchema#>\n\
                    Ontology:\n";

/// Numbers that are written short, as lexical form, datatype and text.
const SHORT: &[(&str, &str, &str)] = &[
    ("0", "integer", "0"),
    ("5", "integer", "5"),
    ("-5", "integer", "-5"),
    ("10", "integer", "10"),
    ("2147483647", "integer", "2147483647"),
    ("-2147483648", "integer", "-2147483648"),
    ("0.0", "decimal", "0.0"),
    ("1.5", "decimal", "1.5"),
    ("-1.5", "decimal", "-1.5"),
    ("+1.5", "decimal", "+1.5"),
    ("01.50", "decimal", "01.50"),
    (
        "3.14159265358979323846",
        "decimal",
        "3.14159265358979323846",
    ),
    ("0.0", "float", "0.0f"),
    ("-0.0", "float", "-0.0f"),
    ("5.0", "float", "5.0f"),
    ("-5.25", "float", "-5.25f"),
    ("0.001", "float", "0.001f"),
    ("123.456", "float", "123.456f"),
    ("1234560.0", "float", "1234560.0f"),
    ("9999990.0", "float", "9999990.0f"),
    ("0.00123456", "float", "0.00123456f"),
];

/// Literals that keep their quotes: W3C's grammar, this reader or the OWL API
/// would have another literal without them, or none.
const QUOTED: &[(&str, &str)] = &[
    ("+5", "integer"),
    ("-0", "integer"),
    ("+0", "integer"),
    ("05", "integer"),
    ("-05", "integer"),
    ("2147483648", "integer"),
    ("-2147483649", "integer"),
    ("99999999999999999999", "integer"),
    ("", "integer"),
    ("-", "integer"),
    (" 5", "integer"),
    ("5 ", "integer"),
    ("5.0", "integer"),
    ("٥", "integer"),
    ("5", "decimal"),
    ("5.", "decimal"),
    (".5", "decimal"),
    ("-.5", "decimal"),
    ("+.5", "decimal"),
    ("+-1.5", "decimal"),
    (".", "decimal"),
    ("1.5.5", "decimal"),
    ("1.5e3", "decimal"),
    ("1.5f", "decimal"),
    ("1.5 ", "decimal"),
    ("5", "float"),
    ("+5.0", "float"),
    ("05.0", "float"),
    ("5.", "float"),
    (".5", "float"),
    ("1.50", "float"),
    ("0.00", "float"),
    ("0.0001", "float"),
    ("10000000.0", "float"),
    ("16777217.0", "float"),
    ("1.234567", "float"),
    // Java writes these so, but before version 19 not all of them.
    ("1.0E7", "float"),
    ("1.0E10", "float"),
    ("1.0E11", "float"),
    ("3.0E10", "float"),
    ("2.0E12", "float"),
    ("-8.0E17", "float"),
    ("1.5E-5", "float"),
    ("-1.23456E37", "float"),
    ("1e3", "float"),
    ("1.0E3", "float"),
    ("1.0E-3", "float"),
    ("1.0e10", "float"),
    ("1.0E+10", "float"),
    ("1.0E010", "float"),
    ("1.0E40", "float"),
    ("1.0E", "float"),
    ("0.0E10", "float"),
    ("10.0E10", "float"),
    ("1.50E10", "float"),
    ("1.5f", "float"),
    ("INF", "float"),
    ("-INF", "float"),
    ("NaN", "float"),
    ("5", "double"),
    ("5.0", "double"),
    ("5", "int"),
    ("5", "nonNegativeInteger"),
    ("5", "string"),
    ("tea@en", "string"),
    ("true", "boolean"),
];

fn quoted(lexical: &str, datatype: &str) -> String {
    if datatype == "string" {
        format!("\"{lexical}\"")
    } else {
        format!("\"{lexical}\"^^xsd:{datatype}")
    }
}

/// A document with `value` in every place where a literal can stand. In the
/// facets the datatype is that of the value.
fn places(value: &str, datatype: &str) -> String {
    format!(
        "{HEAD}
AnnotationProperty: ex:note
DataProperty: ex:d
Class: ex:C
    Annotations: Annotations: ex:note {value} ex:note {value}
    SubClassOf: ex:d value {value}
    SubClassOf: ex:C and (ex:d value {value})
    SubClassOf: Annotations: ex:note {value} ex:d some {{{value}, \"z\"}}
    SubClassOf: ex:d min 2 {{{value}}}
Datatype: ex:T
    EquivalentTo: xsd:{datatype}[>= {value}, < {value}]
Individual: ex:i
    Facts: ex:d {value}
    Facts: not ex:d {value}
"
    )
}

async fn events(document: &str) -> Vec<DocumentEvent> {
    let document_limits = DocumentLimits {
        token_bytes: size(1 << 12),
        prefixes: 4,
    };
    let limits = Limits {
        input_bytes: size(1 << 16),
        iri_bytes: size(1 << 10),
        depth: 32,
    };
    let mut reader = ManchesterReader::new(document.as_bytes(), document_limits)
        .with_class_expressions(limits, None, |_, role| role == NameRole::DataProperty);
    let mut events = Vec::new();
    while let Some(event) = reader
        .next_event()
        .await
        .unwrap_or_else(|error| panic!("{error:?} in {document}"))
    {
        events.push(event);
    }
    events
}

async fn write(events: &[DocumentEvent], short: bool, width: Option<usize>) -> String {
    let limits = RenderLimits {
        output_bytes: size(1 << 16),
        iri_bytes: size(1 << 10),
        depth: 32,
    };
    let mut writer = ManchesterWriter::new(Vec::new(), limits).unwrap();
    if short {
        writer = writer.with_short_numbers();
    }
    if let Some(width) = width {
        writer = writer.with_line_width(size(width));
    }
    for event in events {
        writer.write_event(event).await.unwrap();
    }
    String::from_utf8(writer.finish().unwrap()).unwrap()
}

#[tokio::test]
async fn a_number_is_short_in_every_place() {
    for (lexical, datatype, text) in SHORT {
        let quoted = quoted(lexical, datatype);
        let events_before = events(&places(&quoted, datatype)).await;
        let default = write(&events_before, false, None).await;
        assert_eq!(default.matches(&quoted).count(), 11, "{default}");

        let short = write(&events_before, true, None).await;
        assert_eq!(short, default.replace(&quoted, text), "{quoted}");
        assert_eq!(events(&short).await, events_before, "{short}");
        let narrow = write(&events_before, true, Some(1)).await;
        assert_eq!(events(&narrow).await, events_before, "{narrow}");
    }
}

#[tokio::test]
async fn what_would_read_differently_keeps_its_quotes() {
    for (lexical, datatype) in QUOTED {
        let read = events(&places(&quoted(lexical, datatype), datatype)).await;
        let default = write(&read, false, None).await;
        assert_eq!(write(&read, true, None).await, default, "{lexical}");
    }
}

/// The OWL API gives a number in a facet the datatype that is restricted:
/// `xsd:decimal[>= 5]` has the value `"5"^^xsd:decimal`.
#[tokio::test]
async fn a_facet_of_another_datatype_keeps_its_quotes() {
    let document = format!(
        "{HEAD}
Datatype: ex:T
    EquivalentTo: xsd:decimal[>= \"5\"^^xsd:integer, < \"7.5\"^^xsd:decimal]
Datatype: ex:U
    EquivalentTo: xsd:string[length \"5\"^^xsd:integer]
Class: ex:C
    SubClassOf: ex:d some xsd:nonNegativeInteger[>= \"5\"^^xsd:integer]
"
    );
    let read = events(&document).await;
    let default = write(&read, false, None).await;
    let short = write(&read, true, None).await;
    assert_eq!(short, default.replace("\"7.5\"^^xsd:decimal", "7.5"));
    assert_eq!(events(&short).await, read);
}

/// Every text of up to five of these characters, with each datatype.
#[tokio::test]
async fn every_small_text_reads_back_the_same() {
    let mut texts = vec![String::new()];
    let mut start = 0;
    for _ in 0..5 {
        let end = texts.len();
        for index in start..end {
            for letter in ["0", "7", "+", "-", ".", "E", "e", "f"] {
                texts.push(format!("{}{letter}", texts[index]));
            }
        }
        start = end;
    }
    for datatype in ["integer", "decimal", "float"] {
        for texts in texts.chunks(500) {
            let facts: String = texts
                .iter()
                .map(|text| format!("    Facts: ex:d {}\n", quoted(text, datatype)))
                .collect();
            let read = events(&format!("{HEAD}Individual: ex:i\n{facts}")).await;
            let short = write(&read, true, None).await;
            assert_eq!(events(&short).await, read, "{datatype}");
            for number in short
                .lines()
                .filter_map(|line| line.trim().strip_prefix("Facts: ex:d "))
            {
                let text = match datatype {
                    "float" => number.strip_suffix('f').unwrap_or(number),
                    _ => number,
                };
                let is_quoted = number.starts_with('"');
                assert!(is_quoted || is_in_the_grammar(text, datatype), "{number}");
            }
        }
    }
}

/// The `integerLiteral`, `decimalLiteral` and `floatingPointLiteral` of W3C,
/// <https://www.w3.org/TR/owl2-manchester-syntax/>, without the `f`.
fn is_in_the_grammar(text: &str, datatype: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let unsigned = |text: &str| text.strip_prefix(['+', '-']).unwrap_or(text).to_owned();
    let number = unsigned(text);
    match datatype {
        "integer" => digits(&number),
        "decimal" => number
            .split_once('.')
            .is_some_and(|(whole, fraction)| digits(whole) && digits(fraction)),
        _ => {
            let (mantissa, exponent) = match number.split_once(['e', 'E']) {
                Some((mantissa, exponent)) => (mantissa, Some(exponent)),
                None => (number.as_str(), None),
            };
            exponent.is_none_or(|exponent| digits(&unsigned(exponent)))
                && match mantissa.split_once('.') {
                    Some((whole, fraction)) => {
                        (whole.is_empty() || digits(whole)) && digits(fraction)
                    }
                    None => digits(mantissa),
                }
        }
    }
}

/// `2008` as an annotation value is a number. So a name in the default
/// namespace that looks like one has its colon.
#[tokio::test]
async fn a_name_that_looks_like_a_number_is_never_written_as_one() {
    for local in ["2008", "0", "007", "1.5", "5.0f", "1e3", "1.0E7f"] {
        let document = format!(
            "Prefix: : <http://e.x/>\n{HEAD}
AnnotationProperty: ex:note
Class: ex:C
    Annotations: ex:note <http://e.x/{local}>, ex:note \"2008\"^^xsd:integer
Individual: <http://e.x/{local}>
    Types: {{<http://e.x/{local}>}}
    SameAs: <http://e.x/{local}>, ex:i
"
        );
        let read = events(&document).await;
        for short in [false, true] {
            let text = write(&read, short, None).await;
            assert!(text.contains(&format!("Types: {{:{local}}}\n")), "{text}");
            assert_eq!(events(&text).await, read, "{text}");
            // Every time it occurs, a colon or the full IRI is before it.
            let is_bare = |word: &str| word.trim_matches(['{', '}', ',']) == local;
            let bare = text.split_whitespace().filter(|word| is_bare(word)).count();
            // The number itself, which is written short.
            assert_eq!(bare, usize::from(short && local == "2008"), "{text}");
        }
    }
}

/// `"5@"^^rdf:PlainLiteral` stands for the text `"5"`, which is no number.
#[tokio::test]
async fn a_plain_literal_is_text_with_this_option_too() {
    for (lexical, text) in [("5@", "\"5\""), ("1.5", "\"1.5\""), ("5@en", "\"5\"@en")] {
        let datatype = "http://www.w3.org/1999/02/22-rdf-syntax-ns#PlainLiteral";
        let value = OwlLiteral::typed(lexical, iri(datatype)).unwrap();
        let note = Annotation::new(
            iri("http://example.org/note"),
            AnnotationValue::Literal(value),
        );
        let limits = RenderLimits {
            output_bytes: size(1024),
            iri_bytes: size(128),
            depth: 8,
        };
        let mut writer = ManchesterWriter::new(Vec::new(), limits)
            .unwrap()
            .with_short_numbers();
        for event in [
            DocumentEvent::Ontology(OntologyId::anonymous()),
            DocumentEvent::OntologyAnnotation(Box::new(note)),
            DocumentEvent::End,
        ] {
            writer.write_event(&event).await.unwrap();
        }
        let written = String::from_utf8(writer.finish().unwrap()).unwrap();
        assert!(
            written.trim_end().ends_with(&format!("note> {text}")),
            "{written}"
        );
    }
}
