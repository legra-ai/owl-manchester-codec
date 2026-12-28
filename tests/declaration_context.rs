//! Properties that only an imported ontology declares, asked for while the
//! document is read.

mod outcome;

use std::error::Error;
use std::sync::{Arc, Mutex};

use iri_rfc3987::Iri;
use outcome::{Pieces, expression_limits, iri, outcome, size};
use owl_manchester_codec::{
    DeclarationContext, DeclarationFacts, DeclarationLookupError, DocumentEvent, DocumentLimits,
    ManchesterReader, ParseError, ReadError, ReadFailure,
};
use owl_structural_model::{Entity, EntityKind, EntityKinds};

/// Answers from `facts` after giving up its turn, and notes each question.
#[derive(Clone, Default)]
struct Imports {
    facts: DeclarationFacts,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Imports {
    fn declaring(properties: &[(&str, EntityKind)]) -> Self {
        let mut imports = Self::default();
        for (name, kind) in properties {
            let property = iri(&format!("urn:e:{name}"));
            imports.facts.declare(&Entity::new(*kind, property));
        }
        imports
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl DeclarationContext for Imports {
    async fn declared_kinds(
        &self,
        entity: &Iri<String>,
    ) -> Result<EntityKinds, DeclarationLookupError> {
        tokio::task::yield_now().await;
        self.asked.lock().unwrap().push(entity.as_str().to_owned());
        Ok(self.facts.kinds_of(entity))
    }
}

/// A store that cannot be reached.
struct Broken;

impl DeclarationContext for Broken {
    async fn declared_kinds(&self, _: &Iri<String>) -> Result<EntityKinds, DeclarationLookupError> {
        Err(DeclarationLookupError::new(std::io::Error::other(
            "the store is closed",
        )))
    }
}

fn limits() -> DocumentLimits {
    DocumentLimits {
        token_bytes: size(4096),
        prefixes: 8,
    }
}

fn reader(document: &str, size: usize) -> ManchesterReader<Pieces<'_>> {
    let source = Pieces {
        rest: document.as_bytes(),
        size,
    };
    ManchesterReader::new(source, limits()).with_owl_api_forms(|_| ())
}

async fn declared(document: &str) -> DeclarationFacts {
    let held = size(1 << 20);
    reader(document, 7).declared_properties(held).await.unwrap()
}

/// `document` in two passes, with the declarations of `context`.
async fn with_context(
    document: &str,
    size: usize,
    context: impl DeclarationContext + 'static,
) -> ManchesterReader<Pieces<'_>> {
    reader(document, size)
        .with_declared_properties(expression_limits(), None, declared(document).await)
        .with_declaration_context(context)
}

async fn failure(mut reader: ManchesterReader<Pieces<'_>>) -> ReadFailure {
    loop {
        match reader.next_event().await {
            Ok(event) => assert!(event.is_some(), "the document was read"),
            Err(failure) => {
                let next = reader.next_event().await.unwrap_err();
                assert!(matches!(next.error, ReadError::Stopped));
                return failure;
            }
        }
    }
}

const PROPERTIES: [(&str, EntityKind); 6] = [
    ("p", EntityKind::ObjectProperty),
    ("q", EntityKind::ObjectProperty),
    ("r", EntityKind::ObjectProperty),
    ("s", EntityKind::ObjectProperty),
    ("d", EntityKind::DataProperty),
    ("f", EntityKind::DataProperty),
];

/// Every place where the kind of a property decides, and `own`, which the
/// document declares after its use.
const DOCUMENT: &str = "Prefix: : <urn:e:>\nOntology: <urn:o>\n\
    Class: A SubClassOf: p some (B and (q only (not (r min 2 C)))), inverse s some B,\n\
    inverse (s) max 1 B, p Self, <urn:e:p> value i, d some integer[< 5], own exactly 1 A,\n\
    owl:topObjectProperty some A, <urn:e:d> value true\n\
    HasKey: p, d\n\
    Class: p some A SubClassOf: B\n\
    Individual: i Types: q some A Facts: p true, d true, not p false\n\
    ObjectProperty: own Domain: q some A\n\
    EquivalentProperties: d, f\n\
    DisjointProperties: p, inverse q";

/// The context gives what the same declarations give at once.
#[tokio::test]
async fn the_events_are_those_of_known_declarations() {
    let mut facts = declared(DOCUMENT).await;
    for (name, kind) in PROPERTIES {
        facts.declare(&Entity::new(kind, iri(&format!("urn:e:{name}"))));
    }
    let known = reader(DOCUMENT, 4096).with_declared_properties(expression_limits(), None, facts);
    let expected = outcome(known).await;
    assert_eq!(expected.failure, None);
    assert_eq!(expected.events.last(), Some(&DocumentEvent::End));
    for size in [1, 7, 4096] {
        let reader = with_context(DOCUMENT, size, Imports::declaring(&PROPERTIES)).await;
        assert_eq!(outcome(reader).await, expected, "{size}");
    }
}

#[tokio::test]
async fn each_property_is_asked_for_once_and_no_other_name() {
    let imports = Imports::declaring(&PROPERTIES);
    outcome(with_context(DOCUMENT, 4096, imports.clone()).await).await;
    let mut asked = imports.asked();
    asked.sort_unstable();
    let mut expected = ["p", "q", "r", "s", "d", "f", "own"].map(|name| format!("urn:e:{name}"));
    expected.sort_unstable();
    let (built_in, own): (Vec<_>, Vec<_>) = asked
        .into_iter()
        .partition(|name| name.starts_with("http://www.w3.org/2002/07/owl#"));
    assert_eq!(own, expected);
    assert_eq!(built_in.len(), 1);
}

/// The order of the calls does not matter, and a resolver of the caller works
/// with it too.
#[tokio::test]
async fn it_adds_to_a_resolver() {
    let document = "Prefix: : <urn:e:> Ontology: Class: A SubClassOf: p some A, d some string";
    let imports = Imports::declaring(&[("d", EntityKind::DataProperty)]);
    let reader = reader(document, 7)
        .with_declaration_context(imports)
        .with_class_expressions(expression_limits(), None, |property, role| {
            property.as_str() == "urn:e:p" && role == owl_manchester_codec::NameRole::ObjectProperty
        });
    assert_eq!(outcome(reader).await.failure, None);
}

/// A property that nothing declares is the error that it is without a
/// context, in the same place.
#[tokio::test]
async fn an_unknown_property_stays_the_same_error() {
    for body in [
        "Class: A SubClassOf: p some B,\n B and (unknown some B)",
        "Class: A HasKey:\n p unknown",
        "DisjointProperties: p,\n unknown",
        "Class: A SubClassOf: missing:x some B",
        "Class: A SubClassOf: p some",
        "Class: A SubClassOf: and some B",
        "Class: A SubClassOf: inverse (p some B",
    ] {
        let document = format!("Prefix: : <urn:e:> Ontology:\n{body}");
        let mut facts = declared(&document).await;
        let object = Entity::new(EntityKind::ObjectProperty, iri("urn:e:p"));
        facts.declare(&object);
        let known = reader(&document, 7).with_declared_properties(expression_limits(), None, facts);
        let expected = failure(known).await;
        let imports = Imports::declaring(&[("p", EntityKind::ObjectProperty)]);
        let found = failure(with_context(&document, 7, imports).await).await;
        assert_eq!(found.position, expected.position, "{body}");
        assert_eq!(found.to_string(), expected.to_string(), "{body}");
    }
}

#[tokio::test]
async fn a_property_of_both_kinds_is_ambiguous() {
    let document = "Prefix: : <urn:e:> Ontology: Class: A SubClassOf: p some B ObjectProperty: p";
    let imports = Imports::declaring(&[("p", EntityKind::DataProperty)]);
    let found = failure(with_context(document, 7, imports).await).await;
    assert!(
        matches!(
            found.error,
            ReadError::ClassExpression {
                error: ParseError::AmbiguousProperty { .. },
                ..
            }
        ),
        "{found:?}"
    );
}

#[tokio::test]
async fn a_failed_lookup_names_the_property() {
    for (body, name) in [
        ("Class: A SubClassOf: B,\n B and (p some B)", "p some"),
        ("Class: A HasKey:\n p", "p"),
        ("Individual: i Facts:\n p true", "p true"),
        ("Individual: i Facts: not\n p true", "p true"),
    ] {
        let document = format!("Prefix: : <urn:e:> Ontology:\n{body}");
        let found = failure(with_context(&document, 7, Broken).await).await;
        assert!(matches!(found.error, ReadError::DeclarationLookup { .. }));
        let place = found.position.expect("a place");
        let expected = u64::try_from(document.rfind(name).unwrap()).unwrap();
        assert_eq!(place.byte_offset(), expected, "{body}");
        assert!(found.to_string().ends_with("the store is closed"));
        assert!(found.source().is_none(), "the text has the reason already");
    }
}

/// The answers do not grow with the document: after 1 MiB of them the reader
/// starts again.
#[tokio::test]
async fn the_answers_are_bounded() {
    const PROPERTIES: usize = 1000;
    let long = "x".repeat(2000);
    let mut document = String::from("Prefix: : <urn:e:> Ontology: Class: A SubClassOf: A");
    for _ in 0..2 {
        for number in 0..PROPERTIES {
            document.push_str(&format!(", p{number}{long} Self"));
        }
    }
    let mut facts = DeclarationFacts::new();
    for number in 0..PROPERTIES {
        let property = iri(&format!("urn:e:p{number}{long}"));
        facts.declare(&Entity::new(EntityKind::ObjectProperty, property));
    }
    let imports = Imports {
        facts,
        ..Imports::default()
    };
    let mut expressions = expression_limits();
    expressions.input_bytes = size(4096);
    expressions.iri_bytes = size(4096);
    let mut reader = reader(&document, 4096)
        .with_declared_properties(expressions, None, DeclarationFacts::new())
        .with_declaration_context(imports.clone());
    let mut axioms = 0;
    while let Some(event) = reader.next_event().await.unwrap() {
        axioms += usize::from(matches!(event, DocumentEvent::Axiom(_)));
    }
    assert_eq!(axioms, 2 + 2 * PROPERTIES);
    assert_eq!(imports.asked().len(), 2 * PROPERTIES);
}

/// One expression cannot make the reader hold more than its event may.
#[tokio::test]
async fn one_expression_is_bounded_by_its_event() {
    let namespace = "n".repeat(3000);
    let mut document = format!("Prefix: : <urn:{namespace}:> Ontology: Class: A SubClassOf: A");
    for number in 0..1000 {
        document.push_str(&format!(" and (p{number} Self)"));
    }
    let mut expressions = expression_limits();
    expressions.input_bytes = size(1 << 20);
    expressions.iri_bytes = size(4096);
    let imports = Imports::default();
    let reader = reader(&document, 4096)
        .with_declared_properties(expressions, None, DeclarationFacts::new())
        .with_event_bytes_limit(size(1 << 16))
        .with_declaration_context(imports.clone());
    let found = failure(reader).await;
    assert!(
        matches!(found.error, ReadError::EventLimit { limit, .. } if limit == 1 << 16),
        "{found:?}"
    );
    assert!(imports.asked().len() < 400);
}
