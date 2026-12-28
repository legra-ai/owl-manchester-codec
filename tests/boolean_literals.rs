//! `true` and `false` without quotes, as the OWL API writes them, are
//! booleans where a literal can stand and names elsewhere.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_manchester_codec::{
    DocumentEvent, DocumentLimits, Limits, ManchesterReader, ManchesterWriter, Name, NameRole,
    ReadFailure, RenderLimits, parse_class_expression, parse_data_range,
};
use owl_structural_model::Axiom;

const HEADER: &str = "Prefix: : <urn:n#>\nPrefix: e: <urn:n#>\nOntology: <urn:o>\n";

const fn size(value: usize) -> NonZeroUsize {
    NonZeroUsize::new(value).unwrap()
}

const fn limits() -> Limits {
    Limits {
        input_bytes: size(1024),
        iri_bytes: size(128),
        depth: 8,
    }
}

/// `:age` is a data property, `:both` is both, `:none` is neither.
fn is_role(iri: &Iri<String>, role: NameRole) -> bool {
    match iri.as_str() {
        "urn:n#age" => role == NameRole::DataProperty,
        "urn:n#both" => true,
        "urn:n#none" => false,
        _ => role != NameRole::DataProperty,
    }
}

async fn collect(mut reader: ManchesterReader<&[u8]>) -> Result<Vec<DocumentEvent>, ReadFailure> {
    let mut events = Vec::new();
    while let Some(event) = reader.next_event().await? {
        events.push(event);
    }
    Ok(events)
}

fn reader(document: &str) -> ManchesterReader<&[u8]> {
    let limits = DocumentLimits {
        token_bytes: size(256),
        prefixes: 4,
    };
    ManchesterReader::new(document.as_bytes(), limits)
}

async fn read(body: &str) -> Vec<DocumentEvent> {
    let document = format!("{HEADER}{body}");
    let reader = reader(&document).with_class_expressions(limits(), None, is_role);
    collect(reader).await.unwrap()
}

/// The text with every `true` and `false` as a typed literal.
fn quoted(body: &str) -> String {
    let typed = |word| format!("\"{word}\"^^xsd:boolean");
    body.replace("true", &typed("true"))
        .replace("false", &typed("false"))
}

/// The text with every `true` and `false` as a prefixed name.
fn named(body: &str) -> String {
    body.replace("true", "e:true").replace("false", "e:false")
}

#[tokio::test]
async fn they_are_booleans_where_a_literal_can_stand() {
    for body in [
        "Annotations: owl:deprecated true, Annotations: rdfs:comment false rdfs:label true",
        "Class: :C Annotations: owl:deprecated true",
        "Class: :C SubClassOf: Annotations: rdfs:comment false :D",
        "Individual: :i Facts: :age true, not :age false",
        "Individual: :i Facts: Annotations: rdfs:comment true :both true, :none false",
        "Class: :C SubClassOf: :age value true, :age value false and :D",
        "Class: :C SubClassOf: :age some {true, false}, :age only not {false}",
        "DataProperty: :age Range: {true}, xsd:boolean[pattern true]",
        "Datatype: :T EquivalentTo: {false, true}",
    ] {
        assert_eq!(read(body).await, read(&quoted(body)).await, "{body}");
    }
}

#[tokio::test]
async fn they_are_names_where_only_a_name_can_stand() {
    for body in [
        "Class: true SubClassOf: false, true and :D, :knows some true",
        "Class: :C SubClassOf: {true, false}, :knows value true, :knows some {false}",
        "Class: :C Annotations: true :C",
        "Individual: true Types: false SameAs: false Facts: :knows true, not :knows false",
        "Individual: :i Facts: true :i",
        "AnnotationProperty: true Range: false",
        "DifferentIndividuals: true, false",
    ] {
        assert_eq!(read(body).await, read(&named(body)).await, "{body}");
    }
}

#[tokio::test]
async fn without_a_resolver_a_fact_takes_the_literal() {
    let read = async |body: &str| {
        let document = format!("{HEADER}{body}");
        collect(reader(&document)).await.unwrap()
    };
    let body = "Individual: :i Facts: :knows true";
    assert_eq!(read(body).await, read(&quoted(body)).await);
}

#[tokio::test]
async fn names_that_look_like_them_stay_names() {
    for name in ["True", "TRUE", "truer", "e:true", ":false", "<urn:n#true>"] {
        let events = read(&format!("Class: :C Annotations: rdfs:seeAlso {name}")).await;
        assert!(!format!("{events:?}").contains("boolean"), "{name}");
    }
}

#[test]
fn the_expression_parsers_read_them_too() {
    let class = |text: &str| {
        parse_class_expression(text, limits(), |name, role| match name {
            Name::Full(iri) => Some(iri.into()).filter(|iri| is_role(iri, role)),
            Name::Short(short) => {
                let local = short.trim_start_matches("e:");
                let iri = Iri::parse_owned(format!("urn:n#{local}")).unwrap();
                Some(iri).filter(|iri| is_role(iri, role))
            }
        })
        .unwrap()
    };
    let range = |text: &str| {
        parse_data_range(text, limits(), |name, _| match name {
            Name::Full(iri) => Some(iri.into()),
            Name::Short(_) => None,
        })
        .unwrap()
    };
    let typed = |text: &str| {
        let boolean = "^^<http://www.w3.org/2001/XMLSchema#boolean>";
        text.replace("true", &format!("\"true\"{boolean}"))
    };
    assert_eq!(class("age value true"), class(&typed("age value true")));
    assert_eq!(class("knows value true"), class("knows value e:true"));
    assert_eq!(range("{true, 1}"), range(&typed("{true, 1}")));
}

#[tokio::test]
async fn what_the_writer_writes_reads_back() {
    let body = "Annotations: rdfs:seeAlso e:true, rdfs:comment true
        Individual: e:true
            Annotations: rdfs:seeAlso e:false, rdfs:comment false
            Facts: :knows e:true, :none e:false, :age true
            Types: :knows value e:true, :age value false, {e:true}";
    let events = read(body).await;
    let objects = events.iter().filter(|event| {
        matches!(event, DocumentEvent::Axiom(axiom)
            if matches!(**axiom, Axiom::ObjectPropertyAssertion { .. }))
    });
    assert_eq!(objects.count(), 2);

    let limits = RenderLimits {
        output_bytes: size(1024),
        iri_bytes: size(128),
        depth: 8,
    };
    let mut writer = ManchesterWriter::new(Vec::new(), limits).unwrap();
    for event in &events {
        writer.write_event(event).await.unwrap();
    }
    let text = String::from_utf8(writer.finish().unwrap()).unwrap();
    let typed = "rdf-schema#comment> \"true\"^^<http://www.w3.org/2001/XMLSchema#boolean>";
    assert!(text.contains(typed), "{text}");
    assert!(
        !text.contains(" true") && !text.contains(" false"),
        "{text}"
    );
    let reader = reader(&text).with_class_expressions(self::limits(), None, is_role);
    assert_eq!(collect(reader).await.unwrap(), events, "{text}");
}
