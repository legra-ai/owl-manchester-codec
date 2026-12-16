use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_manchester_codec::{
    DocumentEvent, DocumentLimits, ManchesterReader, RenderError, RenderLimits,
    render_individual_fact,
};
use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, AxiomAnnotations, BlankNodeId, ClassExpression, Individual,
    ObjectPropertyExpression, OwlLiteral,
};

fn iri(value: &str) -> Iri<String> {
    Iri::parse_owned(value.to_owned()).unwrap()
}

fn limits() -> RenderLimits {
    RenderLimits {
        output_bytes: NonZeroUsize::new(512).unwrap(),
        iri_bytes: NonZeroUsize::new(128).unwrap(),
        depth: 0,
    }
}

async fn read_fact(frame: &str, scope: &Iri<String>) -> Axiom {
    let input = format!("Ontology: {frame}");
    let mut reader = ManchesterReader::new(
        input.as_bytes(),
        DocumentLimits {
            token_bytes: NonZeroUsize::new(128).unwrap(),
            prefixes: 0,
        },
    )
    .with_blank_scope(scope.clone());
    let mut facts = Vec::new();
    while let Some(event) = reader.next_event().await.unwrap() {
        match event {
            DocumentEvent::Axiom(axiom) if !matches!(*axiom, Axiom::Declaration { .. }) => {
                facts.push(*axiom)
            }
            DocumentEvent::End => break,
            _ => {}
        }
    }
    assert_eq!(facts.len(), 1, "{frame}");
    facts.pop().unwrap()
}

#[tokio::test]
async fn anonymous_fact_operands_round_trip_through_the_reader() {
    let scope = iri("urn:document");
    let blank = |label: &str| {
        Individual::anonymous(BlankNodeId::try_new(scope.clone(), label.to_owned()).unwrap())
    };
    let property = ObjectPropertyExpression::named(iri("urn:p"));
    for axiom in [
        Axiom::object_property_assertion(property.clone(), blank("a"), blank("b")),
        Axiom::negative_object_property_assertion(
            property.clone(),
            Individual::named(iri("urn:i")),
            blank("b"),
        ),
        Axiom::object_property_assertion(property, blank("a"), Individual::named(iri("urn:j"))),
        Axiom::data_property_assertion(iri("urn:d"), blank("a"), OwlLiteral::string("say \"x\"")),
        Axiom::negative_data_property_assertion(
            iri("urn:d"),
            Individual::named(iri("urn:i")),
            OwlLiteral::string("y"),
        ),
    ] {
        let frame = render_individual_fact(&axiom, limits(), Some(&scope)).unwrap();
        assert_eq!(read_fact(&frame, &scope).await, axiom, "{frame}");
    }
}

#[test]
fn renders_negative_anonymous_fact_frame() {
    let scope = iri("urn:document");
    let blank = Individual::anonymous(BlankNodeId::try_new(scope.clone(), "b".to_owned()).unwrap());
    let axiom = Axiom::negative_object_property_assertion(
        ObjectPropertyExpression::named(iri("urn:p")),
        blank.clone(),
        blank,
    );
    assert_eq!(
        render_individual_fact(&axiom, limits(), Some(&scope)).unwrap(),
        "Individual: _:b\n    Facts: not <urn:p> _:b"
    );
}

#[test]
fn refuses_facts_outside_the_manchester_fact_grammar() {
    let scope = iri("urn:document");
    let foreign =
        Individual::anonymous(BlankNodeId::try_new(iri("urn:other"), "b".to_owned()).unwrap());
    let named = Individual::named(iri("urn:i"));
    let annotated = Axiom::object_property_assertion(
        ObjectPropertyExpression::named(iri("urn:p")),
        named.clone(),
        named.clone(),
    )
    .with_annotations(AxiomAnnotations::new(vec![Annotation::new(
        iri("urn:note"),
        AnnotationValue::Iri(iri("urn:x")),
    )]));
    for (axiom, error) in [
        (
            Axiom::object_property_assertion(
                ObjectPropertyExpression::named(iri("urn:p")),
                named.clone(),
                foreign.clone(),
            ),
            RenderError::BlankNodeScope,
        ),
        (
            Axiom::data_property_assertion(iri("urn:d"), foreign, OwlLiteral::string("x")),
            RenderError::BlankNodeScope,
        ),
        (
            Axiom::object_property_assertion(
                ObjectPropertyExpression::inverse_of(iri("urn:p")),
                named.clone(),
                named.clone(),
            ),
            RenderError::Unsupported,
        ),
        (annotated, RenderError::Unsupported),
        (
            Axiom::class_assertion(ClassExpression::named(iri("urn:C")), named),
            RenderError::Unsupported,
        ),
    ] {
        assert_eq!(
            render_individual_fact(&axiom, limits(), Some(&scope)),
            Err(error)
        );
    }
}

#[test]
fn bounds_rendered_fact_bytes() {
    let named = Individual::named(iri("urn:i"));
    let axiom = Axiom::object_property_assertion(
        ObjectPropertyExpression::named(iri("urn:p")),
        named.clone(),
        named,
    );
    let rendered = render_individual_fact(&axiom, limits(), None).unwrap();
    let mut cap = limits();
    cap.output_bytes = NonZeroUsize::new(rendered.len() - 1).unwrap();
    assert_eq!(
        render_individual_fact(&axiom, cap, None),
        Err(RenderError::OutputLimit {
            limit: rendered.len() - 1
        })
    );
}
