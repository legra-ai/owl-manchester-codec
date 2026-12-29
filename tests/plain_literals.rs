//! Literals with the datatype `rdf:PlainLiteral`: read as the literal that they
//! stand for, and never written.

mod support;

use owl_manchester_codec::DocumentEvent;
use owl_structural_model::{Annotation, AnnotationValue, OwlLiteral};
use rdf_structural_model::{LanguageTag, RDF_PLAIN_LITERAL};
use support::{DataProperties, iri, write};

const DATA: DataProperties = DataProperties(&["d"]);

/// Each text with the literal that it stands for, as it is written.
// bounded: one row for each kind of text.
const FORMS: [(&str, &str); 9] = [
    ("tea@en", "\"tea\"@en"),
    ("a@b@en", "\"a@b\"@en"),
    ("pl@fr", "\"pl\"@fr"),
    ("jane@home", "\"jane\"@home"),
    ("@en", "\"\"@en"),
    ("tea@", "\"tea\""),
    ("tea", "\"tea\""),
    ("", "\"\""),
    ("jane.doe@example.com", "\"jane.doe@example.com\""),
];

/// A document with `literal` in each place that takes one.
fn document(literal: &str) -> String {
    format!(
        "Prefix: : <urn:ex:>\nOntology: <urn:o>\n    Annotations: :a {literal}\n\
         AnnotationProperty: :a\nDataProperty: :d\n\
         Datatype: :t\n    EquivalentTo: {{{literal}}}\n\
         Class: :C\n    Annotations: :a {literal}\n    SubClassOf: :d value {literal}\n\
         Individual: :i\n    Facts: :d {literal}\n"
    )
}

#[tokio::test]
async fn each_form_is_the_literal_that_it_stands_for() {
    for (lexical, short) in FORMS {
        let expected = DATA.read(&document(short)).await;
        for datatype in [&format!("<{RDF_PLAIN_LITERAL}>"), "rdf:PlainLiteral"] {
            let source = document(&format!("\"{lexical}\"^^{datatype}"));
            let (events, written) = DATA.round_trip(&source).await;
            assert_eq!(events, expected, "{source}");
            assert!(!written.contains("PlainLiteral"), "{written}");
        }
    }
}

/// A program can still make a literal with the datatype.
#[tokio::test]
async fn a_literal_with_the_datatype_is_written_as_what_it_stands_for() {
    let annotation = |literal| {
        let value = AnnotationValue::Literal(literal);
        DocumentEvent::OntologyAnnotation(Box::new(Annotation::new(iri("urn:ex:a"), value)))
    };
    let english = LanguageTag::try_new("en".to_owned()).unwrap();
    for (lexical, expected) in [
        ("tea@en", OwlLiteral::language_tagged("tea", english)),
        ("tea@", OwlLiteral::string("tea")),
        ("tea", OwlLiteral::string("tea")),
    ] {
        let mut events = DATA.read("Ontology: <urn:o>\n").await;
        let typed = OwlLiteral::typed(lexical, iri(RDF_PLAIN_LITERAL)).unwrap();
        events.insert(1, annotation(typed));
        let written = write(&events).await;
        assert!(!written.contains("PlainLiteral"), "{written}");
        assert!(DATA.read(&written).await.contains(&annotation(expected)));
    }
}

#[tokio::test]
async fn the_datatype_itself_stays() {
    let source = "Ontology: <urn:o>\nDataProperty: <urn:ex:d>\n    Range: rdf:PlainLiteral\n";
    let (_, written) = DATA.round_trip(source).await;
    assert!(written.contains("PlainLiteral"), "{written}");
}
