//! Names that the OWL API reads in one spelling only.

mod outcome;

use iri_rfc3987::Iri;
use outcome::{iri, size};
use owl_manchester_codec::{
    DocumentEvent, DocumentLimits, Limits, ManchesterReader, ManchesterWriter, NameRole,
    RenderLimits, WriteError,
};
use owl_structural_model::{BuiltInEntity, OwlDatatype, ReservedAnnotationProperty};

const OWL: &str = "http://www.w3.org/2002/07/owl#";
const RDFS: &str = "http://www.w3.org/2000/01/rdf-schema#";
const XSD: &str = "http://www.w3.org/2001/XMLSchema#";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

fn render_limits() -> RenderLimits {
    RenderLimits {
        output_bytes: size(1 << 16),
        iri_bytes: size(1 << 10),
        depth: 32,
    }
}

/// Read a document in which `ex:p` is an object property and `ex:d` a data
/// property.
async fn events(document: &str) -> Vec<DocumentEvent> {
    let document_limits = DocumentLimits {
        token_bytes: size(1 << 12),
        prefixes: 8,
    };
    let limits = Limits {
        input_bytes: size(1 << 16),
        iri_bytes: size(1 << 10),
        depth: 32,
    };
    let known = |property: &Iri<String>, role| {
        let is_data = property.as_str().ends_with("/d");
        is_data == (role == NameRole::DataProperty)
    };
    let mut reader = ManchesterReader::new(document.as_bytes(), document_limits)
        .with_class_expressions(limits, None, known);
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

/// `document` as it is written again, which must read back the same.
async fn rewritten(document: &str) -> String {
    let read = events(document).await;
    let mut writer = ManchesterWriter::new(Vec::new(), render_limits()).unwrap();
    for event in &read {
        writer.write_event(event).await.unwrap();
    }
    let text = String::from_utf8(writer.finish().unwrap()).unwrap();
    assert_eq!(events(&text).await, read, "{text}");
    text
}

/// The OWL API refuses `ex:n ex:abc` if the document has no frame for `ex:abc`.
#[tokio::test]
async fn an_iri_as_an_annotation_value_is_in_full() {
    let text = "Prefix: ex: <http://e.x/>
Ontology: <http://e.x/o>
Annotations: ex:n <http://e.x/ontology>

Class: ex:C
    Annotations: ex:n <http://e.x/entity>
    Annotations: Annotations: ex:n <http://e.x/annotation> ex:n \"x\"
    Annotations: ex:n <http://www.w3.org/2002/07/owl#Thing>
    SubClassOf: Annotations: ex:n <http://e.x/axiom> ex:C

Individual: ex:i
    Facts: Annotations: ex:n <http://e.x/fact> ex:p ex:i
";
    assert_eq!(rewritten(text).await, text);
    // The property, and all other names, stay short.
    let short = text
        .replace("<http://e.x/entity>", "ex:entity")
        .replace("<http://e.x/fact>", "ex:fact");
    assert_eq!(rewritten(&short).await, text);
}

/// It refuses a prefixed name there even if the document has a frame for it.
#[tokio::test]
async fn the_domain_and_range_of_an_annotation_property_are_in_full() {
    let text = "Prefix: ex: <http://e.x/>
Ontology:

Class: ex:C

ObjectProperty: ex:p
    Domain: ex:C
    Range: ex:C

AnnotationProperty: ex:n
    Domain: <http://e.x/C>
    Range: <http://e.x/C>
    Range: <http://www.w3.org/2001/XMLSchema#string>
    SubPropertyOf: ex:m
";
    assert_eq!(rewritten(text).await, text);
}

/// It refuses `<http://www.w3.org/2002/07/owl#Thing>`, `o:Thing` and
/// `r:label`. The grammar pre-defines the four prefixes.
#[tokio::test]
async fn a_built_in_name_has_its_standard_prefix() {
    let body = "
Class: ex:C
    Annotations: rdfs:label \"x\"
    SubClassOf: owl:Thing

Class: owl:Nothing
    SubClassOf: owl:Foo

DataProperty: ex:d
    Range: xsd:integer
    Range: rdfs:Literal

Individual: ex:i
    Facts: ex:d \"5\"^^xsd:integer
    Facts: ex:d \"2020-01-01\"^^xsd:date
";
    let full = |text: &str| {
        text.replace("owl:Foo", &format!("<{OWL}Foo>"))
            .replace("xsd:date", &format!("<{XSD}date>"))
    };
    let document = |prefixes: &str, body: &str| {
        format!("{prefixes}Prefix: ex: <http://e.x/>\nOntology:\n{body}")
    };
    // Not declared. `owl:Foo` and `xsd:date` are no names of OWL 2.
    let text = document("", body);
    assert_eq!(rewritten(&text).await, full(&text));
    // Declared.
    let standard = format!("Prefix: owl: <{OWL}>\nPrefix: xsd: <{XSD}>\n");
    let text = document(&standard, body);
    assert_eq!(rewritten(&text).await, text);
    // Another prefix for the same namespaces, which the invented names use.
    let other = format!("Prefix: o: <{OWL}>\nPrefix: r: <{RDFS}>\nPrefix: x: <{XSD}>\n");
    let text = document(&other, body);
    let expected = text
        .replace("owl:Foo", "o:Foo")
        .replace("xsd:date", "x:date");
    assert_eq!(rewritten(&text).await, expected);
}

/// Every name of the three lists is written with its prefix, and nothing else.
#[tokio::test]
async fn the_built_in_names_are_those_of_owl_2() {
    let terms = BuiltInEntity::ALL
        .map(BuiltInEntity::as_str)
        .into_iter()
        .chain(ReservedAnnotationProperty::ALL.map(ReservedAnnotationProperty::as_str))
        .chain(OwlDatatype::ALL.map(OwlDatatype::as_str));
    for term in terms {
        let (namespace, prefix) = [(OWL, "owl:"), (RDFS, "rdfs:"), (RDF, "rdf:"), (XSD, "xsd:")]
            .into_iter()
            .find(|(namespace, _)| term.starts_with(namespace))
            .unwrap();
        let local = &term[namespace.len()..];
        for (written, name) in [
            (term.to_owned(), format!("{prefix}{local}")),
            (format!("{term}x"), format!("<{term}x>")),
            (
                format!("{namespace}x{local}"),
                format!("<{namespace}x{local}>"),
            ),
        ] {
            let text = rewritten(&format!("Ontology:\nClass: <{written}>\n")).await;
            assert_eq!(text, format!("Ontology:\n\nClass: {name}\n"));
        }
    }
}

/// So `owl:Thing` never has another meaning.
#[tokio::test]
async fn a_standard_prefix_keeps_its_namespace() {
    let mut writer = ManchesterWriter::new(Vec::new(), render_limits()).unwrap();
    let event = DocumentEvent::Prefix {
        name: "owl".to_owned(),
        namespace: iri("http://other.x/"),
    };
    let error = writer.write_event(&event).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "prefix \"owl\" always stands for <http://www.w3.org/2002/07/owl#> in Manchester syntax \
         and cannot be declared for <http://other.x/>"
    );
    let WriteError::StandardPrefix {
        name,
        namespace,
        standard,
    } = error
    else {
        panic!("{error:?}");
    };
    assert_eq!((name.as_str(), standard), ("owl", OWL));
    assert_eq!(*namespace, iri("http://other.x/"));
}
