//! Annotation property ranges accept Manchester datatype keywords.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_manchester_codec::{DocumentEvent, DocumentLimits, ManchesterReader};
use owl_structural_model::Axiom;

fn iri(text: &str) -> Iri<String> {
    Iri::parse_owned(text.to_owned()).unwrap()
}

/// The Manchester specification's quick reference writes `Range: integer` in
/// an annotation property frame. The reader must expand the keyword to its
/// XSD IRI instead of refusing it as a reserved word.
#[tokio::test]
async fn annotation_property_range_expands_datatype_keyword() {
    let text = "Ontology: AnnotationProperty: <urn:p> Range: integer, <urn:r>";
    let limits = DocumentLimits {
        token_bytes: NonZeroUsize::new(64).unwrap(),
        prefixes: 0,
    };
    let mut reader = ManchesterReader::new(text.as_bytes(), limits);
    let mut events = Vec::new();
    while let Some(event) = reader.next_event().await.unwrap() {
        events.push(event);
    }
    for range in ["http://www.w3.org/2001/XMLSchema#integer", "urn:r"] {
        assert!(events.contains(&DocumentEvent::Axiom(Box::new(
            Axiom::annotation_property_range(iri("urn:p"), iri(range))
        ))));
    }
}
