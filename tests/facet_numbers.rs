//! Numbers in facets, which the OWL API reads by the restricted datatype.
//! `owl_api/facets.txt` has what it reads.

mod outcome;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use outcome::size;
use owl_manchester_codec::{
    DocumentEvent, DocumentLimits, FacetNumber, Limits, ManchesterReader, ManchesterWriter,
    NameRole, RenderLimits,
};

const FACETS: &str = include_str!("owl_api/facets.txt");

const TOP: &str = "Prefix: ex: <http://example.org/>
Prefix: owl: <http://www.w3.org/2002/07/owl#>
Prefix: rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#>
Prefix: xsd: <http://www.w3.org/2001/XMLSchema#>
Ontology:
";

/// Every restriction, with the value that the OWL API reads.
fn measured() -> HashMap<&'static str, &'static str> {
    FACETS
        .lines()
        .filter_map(|line| line.split_once(" => "))
        .collect()
}

#[derive(Clone, Copy)]
struct Short {
    numbers: bool,
    facets: bool,
}

const NONE: Short = Short {
    numbers: false,
    facets: false,
};
const NUMBERS: Short = Short {
    numbers: true,
    facets: false,
};
const FACETS_ONLY: Short = Short {
    numbers: false,
    facets: true,
};
const BOTH: Short = Short {
    numbers: true,
    facets: true,
};

/// The events of `document` and the numbers that the reader reports.
async fn read(document: &str) -> (Vec<DocumentEvent>, Vec<FacetNumber>) {
    let document_limits = DocumentLimits {
        token_bytes: size(1 << 12),
        prefixes: 4,
    };
    let limits = Limits {
        input_bytes: size(1 << 16),
        iri_bytes: size(1 << 10),
        depth: 32,
    };
    let found = Arc::new(Mutex::new(Vec::new()));
    let numbers = Arc::clone(&found);
    let mut reader = ManchesterReader::new(document.as_bytes(), document_limits)
        .with_class_expressions(limits, None, |_, role| role == NameRole::DataProperty)
        .with_facet_numbers(move |number| numbers.lock().unwrap().push(number));
    let mut events = Vec::new();
    while let Some(event) = reader
        .next_event()
        .await
        .unwrap_or_else(|error| panic!("{error:?} in {document}"))
    {
        events.push(event);
    }
    let found = found.lock().unwrap().clone();
    (events, found)
}

async fn write(events: &[DocumentEvent], short: Short) -> String {
    let limits = RenderLimits {
        output_bytes: size(1 << 16),
        iri_bytes: size(1 << 10),
        depth: 32,
    };
    let mut writer = ManchesterWriter::new(Vec::new(), limits).unwrap();
    if short.numbers {
        writer = writer.with_short_numbers();
    }
    if short.facets {
        writer = writer.with_short_numbers_in_facets();
    }
    for event in events {
        writer.write_event(event).await.unwrap();
    }
    String::from_utf8(writer.finish().unwrap()).unwrap()
}

/// The restriction in a document of `definition`.
fn restriction(document: &str) -> &str {
    document.split_once("EquivalentTo: ").unwrap().1.trim_end()
}

fn definition(restriction: &str) -> String {
    format!("{TOP}Datatype: ex:T\n    EquivalentTo: {restriction}\n")
}

/// Whether the number keeps its quotes, or gets them, with the option.
fn is_quoted(restriction: &str) -> bool {
    let (datatype, facet) = restriction.split_once('[').unwrap();
    let number = facet.trim_end_matches(']').split_once(' ').unwrap().1;
    let (text, own) = match number.split_once("^^") {
        Some((text, own)) => (text.trim_matches('"'), own),
        None if number.ends_with('f') => (number.trim_end_matches('f'), "xsd:float"),
        None if number.contains('.') => (number, "xsd:decimal"),
        None => (number, "xsd:integer"),
    };
    let fractions = ["xsd:decimal", "xsd:double", "xsd:float"].contains(&datatype);
    let other = ["xsd:dateTime", "owl:real", "owl:rational"].contains(&datatype)
        || facet.starts_with("pattern")
        || datatype == "xsd:string" && facet.starts_with(">=");
    match own {
        "xsd:integer" => other,
        "xsd:decimal" => !fractions || !text.contains('.'),
        "xsd:float" => datatype != "xsd:float" || !text.contains('.'),
        _ => true,
    }
}

#[tokio::test]
async fn the_owl_api_reads_the_same_from_a_number_without_quotes() {
    let measured = measured();
    assert_eq!(measured.len(), 218);
    for (before, value) in &measured {
        let (events, _) = read(&definition(before)).await;
        for short in [FACETS_ONLY, BOTH] {
            let document = write(&events, short).await;
            let after = restriction(&document);
            assert_eq!(after.contains('"'), is_quoted(before), "{before}: {after}");
            assert_eq!(read(&document).await.0, events, "{before}");
            if !after.contains('"') && !before.contains('"') {
                let read = measured.get(after);
                assert_eq!(read, Some(value), "{before}: {after}");
            }
        }
    }
}

/// `with_short_numbers` promises the same literal for everybody.
#[tokio::test]
async fn short_numbers_alone_never_change_what_the_owl_api_reads() {
    let measured = measured();
    for before in measured.keys() {
        let (events, _) = read(&definition(before)).await;
        let quoted = write(&events, NONE).await;
        let short = write(&events, NUMBERS).await;
        if quoted != short
            && let Some(value) = measured.get(restriction(&quoted))
        {
            assert_eq!(measured.get(restriction(&short)), Some(value), "{before}");
        }
    }
}

#[tokio::test]
async fn the_option_is_for_facets_alone() {
    let document = format!(
        "{TOP}
DataProperty: ex:d
Class: ex:C
    SubClassOf: ex:d some xsd:double[>= \"5\"^^xsd:integer, < \"7.5\"^^xsd:decimal]
    SubClassOf: ex:d value \"5\"^^xsd:integer
Individual: ex:i
    Facts: ex:d \"5\"^^xsd:integer
"
    );
    let (events, _) = read(&document).await;
    let quoted = write(&events, NONE).await;
    let in_facets = "[>= \"5\"^^xsd:integer, < \"7.5\"^^xsd:decimal]";
    assert!(quoted.contains(in_facets), "{quoted}");
    let facets = quoted.replace(in_facets, "[>= 5, < 7.5]");
    assert_eq!(write(&events, FACETS_ONLY).await, facets);
    let short = quoted
        .replace("value \"5\"^^xsd:integer", "value 5")
        .replace("Facts: ex:d \"5\"^^xsd:integer", "Facts: ex:d 5");
    assert_eq!(write(&events, NUMBERS).await, short);
    let both = short.replace(in_facets, "[>= 5, < 7.5]");
    assert_eq!(write(&events, BOTH).await, both);
}

/// The reader reports what the option would change for the OWL API, or keep.
#[tokio::test]
async fn the_reader_tells_which_numbers_have_quotes() {
    for before in measured().keys() {
        let (events, found) = read(&definition(before)).await;
        let datatype = before.split_once('[').unwrap().0;
        let own = write(&events, NONE).await;
        let same = own.contains(&format!("\"^^{datatype}]"));
        let expected = !is_quoted(before) && !same;
        let quotes: Vec<_> = found.iter().map(|number| number.quoted).collect();
        let quoted = before.contains('"');
        assert_eq!(
            quotes,
            if expected { vec![quoted] } else { vec![] },
            "{before}"
        );
    }
}

#[tokio::test]
async fn the_reader_reports_the_place_of_every_number() {
    let document = format!(
        "{TOP}
DataProperty: ex:d
    Range: decimal[>= 1, < \"2\"^^integer, <= 3.0]
Class: ex:C
    SubClassOf: Annotations: ex:n 4 ex:d some
        (xsd:double[> 5] or not <http://www.w3.org/2001/XMLSchema#float>[< \"6\"^^<http://www.w3.org/2001/XMLSchema#integer>])
    SubClassOf: ex:d some {{7}}, ex:d value 8, ex:d min 9 xsd:string[length 10, pattern \"10\"]
Class: ex:D
    EquivalentTo: ex:d only xsd:long[<= \"11\"^^xsd:integer, > \"12\"@en, > \"13\"]
AnnotationProperty: ex:n
"
    );
    let (_, found) = read(&document).await;
    let seen: Vec<_> = found
        .iter()
        .map(|number| {
            let start = usize::try_from(number.position.byte_offset()).unwrap();
            let text = document[start..].split([',', ']', '^']).next().unwrap();
            let line = document[..start].matches('\n').count() + 1;
            assert_eq!(number.position.line().get(), line as u64, "{text}");
            (text, number.quoted)
        })
        .collect();
    let expected = [
        ("1", false),
        ("\"2\"", true),
        ("5", false),
        ("\"6\"", true),
        ("10", false),
        ("\"11\"", true),
    ];
    assert_eq!(seen, expected);
}
