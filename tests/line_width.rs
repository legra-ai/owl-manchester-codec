//! Clauses that are too long for a line are opened by fixed rules.

mod outcome;

use outcome::{EVERYTHING, iri, size};
use owl_manchester_codec::{
    Comment, DocumentEvent, DocumentLimits, DocumentPosition, EventComments, Limits,
    ManchesterReader, ManchesterWriter, NameRole, RenderError, RenderLimits, WriteError,
};

/// The prefixes and the header of the documents here.
const TOP: &str = "Prefix: ex: <https://example.com/shop#>
Prefix: skos: <http://www.w3.org/2004/02/skos/core#>
Prefix: dcterms: <http://purl.org/dc/terms/>
Ontology:
";

/// Read a document in which the properties that end in `d`, `e` or `f` are
/// data properties.
async fn events(document: &str) -> Vec<DocumentEvent> {
    let limits = DocumentLimits {
        token_bytes: size(1 << 20),
        prefixes: 40,
    };
    let expressions = Limits {
        input_bytes: size(1 << 26),
        iri_bytes: size(1 << 10),
        depth: 256,
    };
    let resolve = |iri: &iri_rfc3987::Iri<String>, role| {
        let is_data = iri.as_str().ends_with(['d', 'e', 'f']);
        match role {
            NameRole::DataProperty => is_data,
            NameRole::ObjectProperty => !is_data,
            _ => true,
        }
    };
    let mut reader = ManchesterReader::new(document.as_bytes(), limits).with_class_expressions(
        expressions,
        Some(iri("urn:scope")),
        resolve,
    );
    let mut events = Vec::new();
    while let Some(event) = reader
        .next_event()
        .await
        .unwrap_or_else(|e| panic!("{e:?}: {document}"))
    {
        events.push(event);
    }
    events
}

fn writer(width: Option<usize>, output_bytes: usize) -> ManchesterWriter<Vec<u8>> {
    let limits = RenderLimits {
        output_bytes: size(output_bytes),
        iri_bytes: size(1 << 10),
        depth: 256,
    };
    let writer = ManchesterWriter::new(Vec::new(), limits).unwrap();
    let writer = writer.with_blank_scope(iri("urn:scope"));
    match width {
        Some(width) => writer.with_line_width(size(width)),
        None => writer,
    }
}

async fn try_write(
    events: &[DocumentEvent],
    width: Option<usize>,
    output_bytes: usize,
) -> Result<String, WriteError> {
    let mut writer = writer(width, output_bytes);
    for event in events {
        writer.write_event(event).await?;
    }
    Ok(String::from_utf8(writer.finish()?).unwrap())
}

async fn write(events: &[DocumentEvent], width: Option<usize>) -> String {
    try_write(events, width, 1 << 26).await.unwrap()
}

/// The frames of `body` in lines of at most `width` characters. They read back
/// the same, and writing them again changes nothing.
async fn opened(body: &str, width: usize) -> String {
    let source = events(&format!("{TOP}{body}")).await;
    let text = write(&source, Some(width)).await;
    let again = events(&text).await;
    assert_eq!(again, source, "{text}");
    assert_eq!(write(&again, Some(width)).await, text);
    // Only white space differs from what it was.
    let line = write(&source, None).await;
    let solid = |text: &str| text.split_whitespace().collect::<String>();
    assert_eq!(solid(&text), solid(&line));
    text.strip_prefix(TOP).unwrap().to_owned()
}

#[tokio::test]
async fn a_nested_expression_is_opened_where_it_does_not_fit() {
    let frame = "
Class: ex:Teapot
    SubClassOf:
        ex:Pot
        and ex:hasPart some (
            ex:Spout
            and ex:madeOf some ex:Clay
            and ex:connectedTo some ex:TeapotBody
            and ex:hasShape some (ex:Straight or ex:Curved)
        )
        and ex:hasPart exactly 1 ex:Lid
    SubClassOf: ex:hasPart some ex:Handle
";
    assert_eq!(opened(frame, 120).await, frame);
}

#[tokio::test]
async fn annotations_come_on_lines_of_their_own() {
    let frame = "
Class: ex:Teapot
    SubClassOf:
        Annotations:
            skos:note \"Agreed with the shop on 3 March.\",
            Annotations: dcterms:creator ex:Shop dcterms:source <https://example.com/shop/rules>,
            Annotations:
                dcterms:creator ex:Shop,
                dcterms:source <https://example.com/shop/rules/of/the/house>
            skos:example \"A teapot without a lid is a teapot that is broken.\"
        ex:Pot
        and ex:hasPart some ex:Lid
    SubClassOf:
        Annotations: skos:note \"Agreed with the shop on 3 March, and again on 4 May.\"
        ex:hasPart some ex:SomethingToHoldItBy
";
    assert_eq!(opened(frame, 100).await, frame);
}

#[tokio::test]
async fn a_long_text_stays_on_its_line() {
    let frame = "
Class: ex:Teapot
    Annotations: skos:definition \"A pot with a spout, a lid and a handle, in which tea is brewed and from which it is poured into cups.\"@en
    Annotations:
        Annotations: dcterms:source <https://example.com/shop/glossary>
        skos:definition \"A pot with a spout, a lid and a handle, in which tea is brewed and from which it is poured into cups.\"@en
";
    assert_eq!(opened(frame, 120).await, frame);
}

#[tokio::test]
async fn lists_have_their_commas_at_the_end() {
    let axioms = "
DisjointClasses:
    ex:BlackTea,
    ex:Tea and ex:hasColour value ex:Green,
    ex:Tea
        and ex:hasColour value ex:White
        and ex:isMadeOf only ex:YoungLeaves,
    ex:Coffee

Class: ex:Tea
    DisjointUnionOf:
        ex:BlackTea,
        ex:GreenTea,
        ex:WhiteTea
    EquivalentTo:
        {
            ex:Assam,
            ex:Darjeeling,
            ex:Gyokuro
        }
    HasKey:
        ex:grows
        inverse ex:sells
        ex:hasCode

ObjectProperty: ex:hasUncle
    SubPropertyChain:
        ex:hasFather
        o inverse ex:isBrotherOf

Datatype: ex:Percentage
    EquivalentTo:
        xsd:integer[
            >= \"0\"^^xsd:integer,
            <= \"100\"^^xsd:integer
        ]
"
    .replace("xsd:integer", "<http://www.w3.org/2001/XMLSchema#integer>");
    assert_eq!(opened(&axioms, 44).await, axioms);
}

#[tokio::test]
async fn and_within_or_is_one_step_further_in() {
    let frame = "
Class: ex:A
    SubClassOf:
        ex:B and ex:C
        or ex:Longer
            and ex:p some (
                ex:LongerStill
                or not (
                    ex:X
                    and ex:VeryMuchLonger
                )
            )
            and ex:D
        or not ex:E
";
    assert_eq!(opened(frame, 32).await, frame);
}

#[tokio::test]
async fn the_limit_is_exact_and_counts_characters() {
    // Most of these take several bytes.
    for letter in ["x", "é", "茶"] {
        let line =
            |length: usize| format!("    SubClassOf: ex:A or ex:{}\n", letter.repeat(length));
        let length = 120 - line(0).trim_end().len();
        let fits = format!("\nClass: ex:B\n{}", line(length));
        assert_eq!(line(length).trim_end().chars().count(), 120, "{letter}");
        assert_eq!(opened(&fits, 120).await, fits);
        let longer = format!("\nClass: ex:B\n{}", line(length + 1));
        let name = letter.repeat(length + 1);
        let expected =
            format!("\nClass: ex:B\n    SubClassOf:\n        ex:A\n        or ex:{name}\n");
        assert_eq!(opened(&longer, 120).await, expected);
    }
    let line = |length: usize| {
        format!(
            "    SubClassOf: ex:A or ex:d value \"{}\"\n",
            "🫖".repeat(length)
        )
    };
    let fits = format!("\nClass: ex:B\n{}", line(120 - line(0).trim_end().len()));
    assert_eq!(opened(&fits, 120).await, fits);
    assert_ne!(opened(&fits, 119).await, fits);
}

#[tokio::test]
async fn the_limit_is_exact_within_an_axiom() {
    // A line counts its indentation, the `or` before it, and the comma behind.
    let axiom = "
DisjointClasses:
    ex:Aa,
    ex:Bb
        or ex:Cc and ex:Dd and ex:Ee,
    ex:Ff
";
    assert_eq!(opened(axiom, 37).await, axiom);
    let narrow = "
DisjointClasses:
    ex:Aa,
    ex:Bb
        or ex:Cc
            and ex:Dd
            and ex:Ee,
    ex:Ff
";
    assert_eq!(opened(axiom, 36).await, narrow);
}

#[tokio::test]
async fn a_text_with_line_breaks_does_not_fit() {
    let frame = "
Class: ex:A
    Annotations: skos:note \"a\n    (b, c\"
    SubClassOf:
        ex:B
        and ex:d value \"a \n and b\"
        and ex:C
";
    assert_eq!(opened(frame, 1000).await, frame);
}

#[tokio::test]
async fn an_ontology_annotation_is_opened_and_an_import_is_not() {
    let source = events("Ontology: <urn:o> Import: <urn:other> Annotations: Annotations: <urn:p> <urn:x> <urn:q> <urn:y>").await;
    let expected = "Ontology: <urn:o>
Import: <urn:other>
Annotations:
    Annotations: <urn:p> <urn:x>
    <urn:q> <urn:y>
";
    assert_eq!(write(&source, Some(10)).await, expected);
}

#[tokio::test]
async fn every_construct_reads_back_in_every_width() {
    let source = events(EVERYTHING).await;
    let line = write(&source, None).await;
    let expected = events(&line).await;
    for width in 1..200 {
        let text = write(&source, Some(width)).await;
        let again = events(&text).await;
        assert_eq!(again, expected, "{width}: {text}");
        assert_eq!(write(&again, Some(width)).await, text);
        assert_eq!(write(&again, None).await, line);
    }
}

#[tokio::test]
async fn deep_and_wide_axioms_are_opened() {
    let depth = 100;
    let deep = format!(
        "\nClass: ex:A\n    SubClassOf: {}ex:B{}\n",
        "ex:p some (ex:C and ".repeat(depth),
        ")".repeat(depth)
    );
    let text = opened(&deep, 120).await;
    assert!(text.contains(&format!("\n{}and ex:B\n", " ".repeat(4 * (depth + 2)))));

    // Text is compared here: comparing so many operands is slow.
    let names = (0..20_000).map(|index| format!("ex:C{index}"));
    let names = names.collect::<Vec<_>>();
    let line = format!("{TOP}\nDisjointClasses: {}\n", names.join(", "));
    let text = write(&events(&line).await, Some(120)).await;
    let expected = names.join(",\n    ");
    assert!(text == format!("{TOP}\nDisjointClasses:\n    {expected}\n"));
    assert!(write(&events(&text).await, None).await == line);
}

#[tokio::test]
async fn the_spaces_count_for_the_output_limit() {
    let source = events("Ontology: DisjointClasses: <urn:some:name>, <urn:other:name>").await;
    let text = "\nDisjointClasses:\n    <urn:some:name>,\n    <urn:other:name>\n";
    let limit = text.len();
    let written = try_write(&source, Some(30), limit).await.unwrap();
    assert_eq!(written, format!("Ontology:\n{text}"));
    let error = try_write(&source, Some(30), limit - 1).await;
    let limit = limit - 1;
    assert!(
        matches!(error, Err(WriteError::Render(RenderError::OutputLimit { limit: named })) if named == limit)
    );
    // On one line it fits.
    try_write(&source, None, limit).await.unwrap();
}

#[tokio::test]
async fn comments_do_not_count() {
    let comment = |text: &str| [Comment::new(text.into(), DocumentPosition::START, false)];
    let clause = "    SubClassOf: ex:B and ex:C";
    let source = events(&format!("{TOP}Class: ex:A\n{clause}")).await;
    for (width, written) in [
        (clause.len(), clause),
        (
            clause.len() - 1,
            "    SubClassOf:\n        ex:B\n        and ex:C",
        ),
    ] {
        let mut writer = writer(Some(width), 1 << 16);
        for event in &source {
            let both = EventComments {
                above: &comment(" above"),
                beside: &comment(" beside"),
            };
            if matches!(event, DocumentEvent::Axiom(_)) {
                writer.write_commented(event, both).await.unwrap();
            } else {
                writer.write_event(event).await.unwrap();
            }
        }
        let text = String::from_utf8(writer.finish().unwrap()).unwrap();
        let expected =
            format!("\n# above\nClass: ex:A # beside\n    # above\n{written} # beside\n");
        assert_eq!(text, format!("{TOP}{expected}"));
    }
}
