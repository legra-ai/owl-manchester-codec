//! Brackets in class expressions: where the grammar needs them, and where only
//! the OWL API does.

mod support;

use support::DataProperties;

const DATA: DataProperties = DataProperties(&["d"]);

const HEAD: &str = "Prefix: : <http://e.x/>
Prefix: xsd: <http://www.w3.org/2001/XMLSchema#>
Ontology:

ObjectProperty: :p

DataProperty: :d

Individual: :i

Class: :B

Class: :C

Class: :A
";

/// The class expressions of `texts`, as the writer writes them.
async fn written(texts: &[String]) -> Vec<String> {
    let clauses: String = texts
        .iter()
        .map(|text| format!("    SubClassOf: {text}\n"))
        .collect();
    let (events, document) = DATA.round_trip(&format!("{HEAD}{clauses}")).await;
    assert_eq!(DATA.read(&document).await, events);
    let written: Vec<_> = document
        .lines()
        .filter_map(|line| line.strip_prefix("    SubClassOf: "))
        .map(str::to_owned)
        .collect();
    assert_eq!(written.len(), texts.len());
    written
}

#[tokio::test]
async fn an_operand_that_does_not_stand_alone_has_brackets() {
    let cases = [
        // Behind `not` and as a filler.
        "not :B",
        "not {:i}",
        "not (:p some :B)",
        "not (:p value :i)",
        "not (:p Self)",
        "not (:p min 1)",
        "not (inverse :p some :B)",
        "not (:d value \"x\")",
        "not (not :B)",
        ":p some {:i}",
        ":p some (:p some :B)",
        ":p only (not :B)",
        ":p min 1 (:p some :B)",
        ":p max 1 (not :B)",
        ":p exactly 1 (:d some xsd:integer)",
        "inverse :p some (inverse :p only :B)",
        // `and` within `or` in a data range, which the OWL API misreads.
        ":d some ((xsd:string and xsd:integer) or xsd:string)",
        ":d only (xsd:string or (xsd:string and xsd:integer))",
        // The last one ends in a data range as well.
        "(:d some xsd:integer) and :B",
        ":B or (:d min 1)",
        "(:B and (:d only (not xsd:integer))) or :C",
    ];
    // The last case is written with fewer brackets.
    let expected = cases.map(|text| match text {
        "(:B and (:d only (not xsd:integer))) or :C" => {
            ":B and (:d only not xsd:integer) or :C".to_owned()
        }
        text => text.to_owned(),
    });
    assert_eq!(written(&cases.map(str::to_owned)).await, expected);
}

/// Both the grammar and the OWL API read these.
#[tokio::test]
async fn others_have_none() {
    let cases = [
        ":p some :B and :p value :i and :C",
        ":B or not :C or :p Self",
        "not :B and inverse :p some :B or :d value \"x\" and :C",
        ":d some not xsd:integer",
        ":B and :C or :B",
        ":d some (xsd:integer or not {\"x\"} or xsd:string)",
        ":p min 1 and :B",
    ];
    assert_eq!(
        written(&cases.map(str::to_owned)).await,
        cases.map(str::to_owned)
    );
}

/// Every construct within every other one, two deep.
#[tokio::test]
async fn every_combination_reads_back() {
    let texts = combinations();
    assert_eq!(
        texts.len(),
        CLASS_COMBINATIONS + RANGE_COMBINATIONS + WIDE_COMBINATIONS
    );
    written(&texts).await;
}

const INNER: [&str; 17] = [
    ":B",
    "{:i}",
    "(:p some :B)",
    "(:p only :B)",
    "(:p value :i)",
    "(:p Self)",
    "(:p min 1 :B)",
    "(:p max 1)",
    "(inverse :p exactly 1 :B)",
    "(:d some xsd:integer)",
    "(:d only {\"x\"})",
    "(:d value \"x\")",
    "(:d min 1 xsd:integer)",
    "(:d max 1)",
    "(not :B)",
    "(:B and :C)",
    "(:B or :C)",
];

/// `*` is the operand.
const OUTER: [&str; 13] = [
    "(not *)",
    "(:p some *)",
    "(:p only *)",
    "(inverse :p some *)",
    "(:p min 1 *)",
    "(:p max 1 *)",
    "(:p exactly 1 *)",
    "(* and :C)",
    "(:C and *)",
    "(:C and * and :B)",
    "(* or :C)",
    "(:C or *)",
    "(:C or * or :B)",
];

const INNER_RANGE: [&str; 6] = [
    "xsd:string",
    "{\"x\"}",
    "xsd:integer[>= \"0\"^^xsd:integer]",
    "(not xsd:string)",
    "(xsd:string and xsd:integer)",
    "(xsd:string or xsd:integer)",
];

const OUTER_RANGE: [&str; 5] = [
    "(not *)",
    "(* and xsd:string)",
    "(xsd:string and *)",
    "(* or xsd:string)",
    "(xsd:string or *)",
];

/// A data range within these.
const RESTRICTION: [&str; 5] = [
    ":d some *",
    ":d only *",
    ":d min 1 *",
    "(:d max 1 *) and :B",
    ":B or (:d exactly 1 *)",
];

/// Three and more members, and both operators on both sides.
const WIDE_RANGE: [&str; 14] = [
    "(* and xsd:string and xsd:boolean)",
    "(xsd:string and * and xsd:boolean)",
    "(* or xsd:string or xsd:boolean)",
    "(xsd:string or * or xsd:boolean)",
    "(* or (xsd:string and xsd:boolean) or xsd:date)",
    "(xsd:string or (* and xsd:boolean) or xsd:date)",
    "(xsd:string or (xsd:boolean and *) or xsd:date)",
    "(xsd:string or (xsd:boolean and xsd:date) or *)",
    "((* and xsd:string) or (xsd:boolean and xsd:date))",
    "((xsd:string and xsd:boolean) or (xsd:date and *))",
    "((* and xsd:string and xsd:boolean) or xsd:date)",
    "(xsd:string or (xsd:boolean and xsd:date and *))",
    "((* or xsd:string) and (xsd:boolean or xsd:date))",
    "(xsd:string and (xsd:boolean or *) and xsd:date)",
];

const CLASS_COMBINATIONS: usize = OUTER.len() * (1 + OUTER.len()) * INNER.len();
const RANGE_COMBINATIONS: usize =
    RESTRICTION.len() * (1 + OUTER_RANGE.len() * (1 + OUTER_RANGE.len())) * INNER_RANGE.len();
const WIDE_COMBINATIONS: usize =
    RESTRICTION.len() * WIDE_RANGE.len() * (1 + OUTER_RANGE.len()) * INNER_RANGE.len();

/// Each with brackets around everything that is not a name or in braces.
fn combinations() -> Vec<String> {
    let within = |outer: &[&str], inner: &[String]| -> Vec<String> {
        outer
            .iter()
            .flat_map(|outer| inner.iter().map(|inner| outer.replace('*', inner)))
            .collect()
    };
    let classes = within(&OUTER, &INNER.map(str::to_owned));
    let nested = within(&OUTER, &classes);
    let mut ranges = INNER_RANGE.map(str::to_owned).to_vec();
    let single = within(&OUTER_RANGE, &ranges);
    let double = within(&OUTER_RANGE, &single);
    let mut members = ranges.clone();
    members.extend(single.iter().cloned());
    ranges.extend(within(&WIDE_RANGE, &members));
    ranges.extend(single);
    ranges.extend(double);
    let mut all = classes;
    all.extend(nested);
    all.extend(within(&RESTRICTION, &ranges));
    all
}
