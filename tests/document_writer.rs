//! Framing policy, ordering and failure behaviour of the document writer.

mod support;

use std::{io, num::NonZeroUsize};

use owl_manchester_codec::{
    AsyncManchesterWriter, DocumentEvent, ManchesterWriter, RenderError, RenderLimits, WriteError,
};
use owl_structural_model::{
    Annotation, AnnotationSubject, AnnotationValue, Axiom, ClassExpression, DataRange, Entity,
    Individual, KeyProperties, ObjectPropertyExpression, OntologyId, OwlLiteral,
};
use rdf_structural_model::{BaseDirection, LanguageTag};
use support::{DataProperties, Document, iri, render_limits, write, writer};

const NO_DATA: DataProperties = DataProperties(&[]);

fn class(name: &str) -> ClassExpression {
    ClassExpression::named(iri(&format!("urn:{name}")))
}

fn property(name: &str) -> ObjectPropertyExpression {
    ObjectPropertyExpression::named(iri(&format!("urn:{name}")))
}

fn individual(name: &str) -> Individual {
    Individual::named(iri(&format!("urn:{name}")))
}

fn ontology() -> DocumentEvent {
    DocumentEvent::Ontology(OntologyId::anonymous())
}

fn axiom(axiom: Axiom) -> DocumentEvent {
    DocumentEvent::Axiom(Box::new(axiom))
}

fn comment(text: &str) -> owl_structural_model::AxiomAnnotations {
    owl_structural_model::AxiomAnnotations::new(vec![Annotation::new(
        iri("urn:comment"),
        AnnotationValue::Literal(OwlLiteral::string(text)),
    )])
}

#[test]
fn groups_consecutive_axioms_by_frame_subject() {
    let events = [
        ontology(),
        axiom(Axiom::sub_class_of(class("A"), class("B"))),
        axiom(Axiom::sub_class_of(class("A"), class("C")).with_annotations(comment("why"))),
        axiom(Axiom::disjoint_classes(vec![class("D"), class("A")]).unwrap()),
        axiom(Axiom::equivalent_classes(vec![class("B"), class("C")]).unwrap()),
        axiom(Axiom::sub_class_of(class("A"), class("D"))),
        axiom(Axiom::inverse_object_properties(
            ObjectPropertyExpression::inverse_of(iri("urn:p")),
            property("q"),
        )),
        axiom(Axiom::class_assertion(class("A"), individual("a"))),
        axiom(Axiom::same_individual(vec![individual("b"), individual("a")]).unwrap()),
        DocumentEvent::End,
    ];
    assert_eq!(
        write(&events),
        "Ontology:\n\nClass: <urn:A>\n    SubClassOf: <urn:B>\n    SubClassOf: Annotations: \
         <urn:comment> \"why\" <urn:C>\n    DisjointWith: <urn:D>\n\nEquivalentClasses: <urn:B>, \
         <urn:C>\n\nClass: <urn:A>\n    SubClassOf: <urn:D>\n\nObjectProperty: <urn:q>\n    \
         InverseOf: inverse <urn:p>\n\nIndividual: <urn:a>\n    Types: <urn:A>\n    SameAs: \
         <urn:b>\n"
    );
}

#[tokio::test]
async fn undeclared_frames_read_back_with_their_implied_declarations() {
    let mut events = vec![
        ontology(),
        axiom(Axiom::datatype_definition(
            iri("urn:D"),
            DataRange::datatype(iri("urn:E")),
        )),
        axiom(Axiom::datatype_definition(
            iri("urn:D"),
            DataRange::datatype(iri("urn:F")),
        )),
        DocumentEvent::End,
    ];
    let written = write(&events);
    assert_eq!(written.matches("\nDatatype: <urn:D>\n").count(), 2);
    let declaration = axiom(Axiom::declaration(Entity::datatype(iri("urn:D"))));
    events.splice(1..1, [declaration.clone(), declaration]);
    assert_eq!(
        Document::new(&NO_DATA.read(&written).await),
        Document::new(&events)
    );
}

#[test]
fn refuses_axioms_without_a_manchester_form() {
    let directional = OwlLiteral::directional(
        "x",
        LanguageTag::try_new("en".to_owned()).unwrap(),
        BaseDirection::Rtl,
    );
    for (value, expected) in [
        (
            Axiom::sub_class_of(
                ClassExpression::object_complement_of(class("A")),
                class("B"),
            ),
            "a general class axiom",
        ),
        (
            Axiom::functional_object_property(ObjectPropertyExpression::inverse_of(iri("urn:p"))),
            "a characteristic of an inverse property",
        ),
        (
            Axiom::object_property_assertion(
                ObjectPropertyExpression::inverse_of(iri("urn:p")),
                individual("a"),
                individual("b"),
            ),
            "a fact with an inverse property",
        ),
        (
            Axiom::declaration(Entity::class(iri("urn:A"))).with_annotations(comment("x")),
            "an annotated declaration",
        ),
        (
            Axiom::has_key(
                ClassExpression::object_complement_of(class("A")),
                KeyProperties::try_new(vec![property("p")], Vec::new()).unwrap(),
            ),
            "a key on a class expression",
        ),
    ] {
        let mut writer = writer();
        writer.write_event(&ontology()).unwrap();
        assert!(matches!(
            writer.write_event(&axiom(value)),
            Err(WriteError::Unsupported { construct }) if construct == expected
        ));
    }
    let mut writer = writer();
    writer.write_event(&ontology()).unwrap();
    let fact = Axiom::data_property_assertion(iri("urn:p"), individual("a"), directional);
    assert!(matches!(
        writer.write_event(&axiom(fact)),
        Err(WriteError::Render(RenderError::Unsupported))
    ));
    let note = Axiom::annotation_assertion(
        iri("urn:comment"),
        AnnotationSubject::Iri(iri("urn:A")),
        AnnotationValue::Iri(iri("urn:B")),
    );
    assert!(matches!(
        writer.write_event(&axiom(note.clone())),
        Err(WriteError::UnframedAnnotation)
    ));
    // A failed render writes nothing and the writer continues.
    writer
        .write_event(&axiom(Axiom::declaration(Entity::class(iri("urn:A")))))
        .unwrap();
    writer.write_event(&axiom(note)).unwrap();
    writer.write_event(&DocumentEvent::End).unwrap();
    assert_eq!(
        String::from_utf8(writer.finish().unwrap()).unwrap(),
        "Ontology:\n\nClass: <urn:A>\n    Annotations: <urn:comment> <urn:B>\n"
    );
}

#[test]
fn enforces_document_order_and_prefix_names() {
    let mut writer = writer();
    assert!(matches!(
        writer.write_event(&axiom(Axiom::declaration(Entity::class(iri("urn:A"))))),
        Err(WriteError::OutOfOrder { event: "Axiom", .. })
    ));
    for (name, namespace) in [("Class", "urn:x#"), ("owl", "urn:x#"), ("a b", "urn:x#")] {
        assert!(matches!(
            writer.write_event(&DocumentEvent::Prefix {
                name: name.to_owned(),
                namespace: iri(namespace),
            }),
            Err(WriteError::PrefixDeclaration { .. })
        ));
    }
    writer.write_event(&ontology()).unwrap();
    writer
        .write_event(&axiom(Axiom::declaration(Entity::class(iri("urn:A")))))
        .unwrap();
    let annotation = Annotation::new(iri("urn:p"), AnnotationValue::Iri(iri("urn:v")));
    assert!(matches!(
        writer.write_event(&DocumentEvent::OntologyAnnotation(Box::new(annotation))),
        Err(WriteError::OutOfOrder {
            event: "OntologyAnnotation",
            ..
        })
    ));
    assert!(matches!(writer.finish(), Err(WriteError::Incomplete)));
}

#[test]
fn bounds_each_event_and_requires_the_blank_scope() {
    let limits = RenderLimits {
        output_bytes: NonZeroUsize::new(24).unwrap(),
        ..render_limits()
    };
    let mut writer = ManchesterWriter::new(Vec::new(), limits).unwrap();
    writer.write_event(&ontology()).unwrap();
    let long = Axiom::declaration(Entity::class(iri("urn:a-class-name-beyond-the-bound")));
    assert!(matches!(
        writer.write_event(&axiom(long)),
        Err(WriteError::Render(RenderError::OutputLimit { limit: 24 }))
    ));
    let blank = owl_structural_model::BlankNodeId::try_new(iri("urn:s"), "b".to_owned()).unwrap();
    let anonymous = Axiom::class_assertion(class("A"), Individual::anonymous(blank));
    assert!(matches!(
        writer.write_event(&axiom(anonymous)),
        Err(WriteError::Render(RenderError::BlankNodeScope))
    ));
}

struct FailingSink;

impl io::Write for FailingSink {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::other("sink failed"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_failed_sink_stops_both_writers() {
    let mut writer = ManchesterWriter::new(FailingSink, render_limits()).unwrap();
    assert!(matches!(
        writer.write_event(&ontology()),
        Err(WriteError::Io(_))
    ));
    assert!(matches!(
        writer.write_event(&ontology()),
        Err(WriteError::Stopped)
    ));
    assert!(matches!(writer.finish(), Err(WriteError::Stopped)));

    let (sink, source) = tokio::io::duplex(64);
    drop(source);
    let mut writer = AsyncManchesterWriter::new(sink, render_limits()).unwrap();
    assert!(matches!(
        writer.write_event(&ontology()).await,
        Err(WriteError::Io(_))
    ));
    assert!(matches!(
        writer.write_event(&ontology()).await,
        Err(WriteError::Stopped)
    ));
}
