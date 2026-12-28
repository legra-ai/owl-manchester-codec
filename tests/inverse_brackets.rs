//! `inverse (p)`, as the OWL API writes it, is `inverse p`.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_manchester_codec::{
    DocumentEvent, DocumentLimits, Limits, ManchesterReader, Name, NameRole, ParseError, ReadError,
    ReadFailure, parse_class_expression,
};
use owl_structural_model::ClassExpression;

fn limits() -> Limits {
    let size = |value| NonZeroUsize::new(value).unwrap();
    Limits {
        input_bytes: size(1024),
        iri_bytes: size(128),
        depth: 8,
    }
}

fn is_role(iri: &Iri<String>, role: NameRole) -> bool {
    (role == NameRole::DataProperty) == (iri.as_str() == "urn:age")
}

fn parse(text: &str) -> Result<ClassExpression, ParseError> {
    parse_class_expression(text, limits(), |name, role| match name {
        Name::Full(name) => Some(name.into()).filter(|name| is_role(name, role)),
        Name::Short(_) => None,
    })
}

async fn read(document: &str) -> Result<Vec<DocumentEvent>, ReadFailure> {
    let document_limits = DocumentLimits {
        token_bytes: NonZeroUsize::new(256).unwrap(),
        prefixes: 1,
    };
    let mut reader = ManchesterReader::new(document.as_bytes(), document_limits)
        .with_class_expressions(limits(), None, is_role);
    let mut events = Vec::new();
    while let Some(event) = reader.next_event().await? {
        events.push(event);
    }
    Ok(events)
}

/// The text with the brackets left out.
fn plain(text: &str) -> String {
    text.replace(['(', ')'], " ")
}

#[test]
fn class_expressions_take_brackets() {
    for text in [
        "inverse (<urn:p>) some <urn:C>",
        "not inverse(<urn:p>)Self",
        "<urn:C> and inverse ( <urn:p> ) min 2 <urn:D>",
        "<urn:C> that inverse (<urn:p>) only <urn:D>",
    ] {
        assert_eq!(parse(text).unwrap(), parse(&plain(text)).unwrap(), "{text}");
    }
}

#[tokio::test]
async fn documents_take_brackets_wherever_a_property_stands() {
    let document = "Ontology:
        ObjectProperty: <urn:p>
            SubPropertyOf: inverse (<urn:q>), inverse(<urn:r>)
            EquivalentTo: inverse # comments
                ( # may stand
                <urn:q> # anywhere
                )
            InverseOf: Annotations: <urn:n> <urn:v> inverse (<urn:q>)
            SubPropertyChain: inverse (<urn:q>) o <urn:r> o inverse (<urn:p>)
        Class: <urn:C>
            SubClassOf: inverse (<urn:p>) some <urn:D>, <urn:E>
            HasKey: inverse (<urn:p>) <urn:age> inverse (<urn:q>)
        EquivalentProperties: inverse (<urn:p>), <urn:q>";
    let without = document
        .replace("( #", "#")
        .replace("\n                )", "");
    let events = read(document).await.unwrap();
    assert_eq!(events, read(&plain(&without)).await.unwrap());
    assert_eq!(events.len(), 13);
    let inverses = format!("{events:?}").matches("InverseOf(").count();
    assert_eq!(inverses, document.matches("inverse").count());
}

#[tokio::test]
async fn brackets_without_a_property_or_an_end_are_refused() {
    for (text, expected, at) in [
        (
            "inverse (<urn:p> some <urn:C>",
            "closing parenthesis",
            "some",
        ),
        ("inverse <urn:p>) some <urn:C>", "restriction operator", ")"),
        (
            "(inverse (<urn:p>)) some <urn:C>",
            "restriction operator",
            ")) some",
        ),
    ] {
        let error = parse(text).unwrap_err();
        let offset = text.find(at).unwrap() + usize::from(at.len() > 5);
        assert!(
            matches!(error, ParseError::Syntax { expected: found, offset: place }
                if found == expected && place == offset),
            "{text}: {error:?}"
        );
    }
    assert!(parse("inverse () some <urn:C>").is_err());

    let start = "Ontology: ObjectProperty: <urn:p> SubPropertyOf: ";
    let error = read(&format!("{start}inverse (<urn:q> , <urn:r>"))
        .await
        .unwrap_err();
    assert!(
        matches!(error.error, ReadError::Syntax { expected: "closing parenthesis", offset }
            if offset == start.len() + 17),
        "{error:?}"
    );
    for end in [
        "inverse (<urn:q>",
        "inverse ()",
        "inverse (",
        "inverse <urn:q>)",
        "(<urn:q>)",
    ] {
        assert!(read(&format!("{start}{end}")).await.is_err(), "{end}");
    }
}
