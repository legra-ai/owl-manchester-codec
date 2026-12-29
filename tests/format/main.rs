//! The codec as a format for a program that takes any.
#![cfg(feature = "format")]

mod unreliable;

use std::{future::poll_fn, num::NonZeroU64, pin::Pin, sync::Arc};

use futures_core::Stream;
use iri_rfc3987::Iri;
use owl_manchester_codec::{ManchesterFormat, ReadError};
use owl_structural_model::{
    AxiomKind, DeclarationFacts, DocumentItem, DocumentLocation, DocumentSyntax, Entity,
    EntityKind, FormatError, FormatErrorKind, FormatInput, NoDeclarations, OntologyFormat,
    OntologyId, OpenedDocument, Passes, ReadOnce,
};
use unreliable::Unreliable;

const SYNTAX: DocumentSyntax = DocumentSyntax::Manchester;

/// `places` is declared after its use, and `pays` in the import.
const SHOP: &str = r#"Prefix: : <https://example.com/>
Ontology: <https://example.com/shop> <https://example.com/shop/1>
Import: <https://example.com/sales>
Annotations: :note "Shop"
Class: :Customer
    SubClassOf: :places some :Order
    SubClassOf: :pays some :Order
ObjectProperty: :places
"#;

/// The declarations of the import.
fn sales() -> DeclarationFacts {
    [&Entity::new(
        EntityKind::ObjectProperty,
        iri("https://example.com/pays"),
    )]
    .into_iter()
    .collect()
}

fn iri(value: &str) -> Iri<String> {
    Iri::parse(value).expect("an IRI").into()
}

fn shop() -> DocumentLocation {
    DocumentLocation::new(iri("file:///shop"))
}

fn input<'a>(text: &str, location: &'a DocumentLocation) -> FormatInput<'a, Arc<[u8]>> {
    FormatInput::new(text.as_bytes().into(), location, SYNTAX)
}

async fn items<S>(document: OpenedDocument<S>) -> Vec<Result<DocumentItem, FormatError>>
where
    S: Stream<Item = Result<DocumentItem, FormatError>> + Unpin,
{
    let (_, mut stream, passed_over) = document.split();
    assert!(passed_over.is_nothing());
    let mut items = Vec::new();
    while let Some(item) = poll_fn(|context| Pin::new(&mut stream).poll_next(context)).await {
        items.push(item);
    }
    items
}

#[tokio::test]
async fn a_document_opens_with_its_header_and_its_items() {
    let location = shop();
    assert!(ManchesterFormat.reads(SYNTAX));
    assert!(!ManchesterFormat.reads(DocumentSyntax::Functional));
    assert_eq!(ManchesterFormat.passes(SYNTAX), Passes::Two);
    let opened = ManchesterFormat
        .open(input(SHOP, &location), sales())
        .await
        .unwrap();
    let id = OntologyId::try_new(
        Some(iri("https://example.com/shop")),
        Some(iri("https://example.com/shop/1")),
    );
    assert_eq!(opened.header().id(), &id.unwrap());
    let imports: Vec<_> = opened
        .header()
        .imports()
        .map(|it| it.iri().as_str())
        .collect();
    assert_eq!(imports, ["https://example.com/sales"]);

    let items = items(opened).await;
    assert!(matches!(items[0], Ok(DocumentItem::OntologyAnnotation(_))));
    let kinds: Vec<_> = items[1..]
        .iter()
        .map(|item| match item {
            Ok(DocumentItem::Axiom(axiom)) => axiom.kind(),
            other => panic!("unexpected: {other:?}"),
        })
        .collect();
    assert_eq!(
        kinds,
        [
            AxiomKind::Declaration,
            AxiomKind::SubClassOf,
            AxiomKind::SubClassOf,
            AxiomKind::Declaration
        ]
    );
}

#[tokio::test]
async fn the_summary_the_name_and_the_kinds_agree() {
    let location = shop();
    let summary = ManchesterFormat
        .summarize(input(SHOP, &location))
        .await
        .unwrap();
    let places = iri("https://example.com/places");
    assert!(
        summary
            .declarations()
            .kinds_of(&places)
            .contains(EntityKind::ObjectProperty)
    );
    let name = ManchesterFormat.name(input(SHOP, &location)).await.unwrap();
    assert_eq!(name.as_ref(), Some(summary.header().id()));
    let kinds = ManchesterFormat
        .declared_kinds(input(SHOP, &location), &places)
        .await
        .unwrap();
    assert!(kinds.contains(EntityKind::ObjectProperty));
}

/// Without the import, the kind of `pays` is not known: an error with its
/// line, and never a guess.
#[tokio::test]
async fn an_error_has_its_line_and_the_error_of_the_codec() {
    let location = shop();
    let opened = ManchesterFormat
        .open(input(SHOP, &location), NoDeclarations)
        .await
        .unwrap();
    let items = items(opened).await;
    let error = items.last().unwrap().as_ref().unwrap_err();
    assert_eq!(error.kind(), FormatErrorKind::Decode);
    assert_eq!(error.position().map(|at| at.line()), NonZeroU64::new(7));
    assert!(error.cause().unwrap().is::<ReadError>());
}

/// A valid document that is larger than the reader takes is not a broken one.
#[tokio::test]
async fn a_name_beyond_the_limit_is_an_error_of_that_kind() {
    let location = shop();
    let long = SHOP.replace("/sales", &"/sales".repeat(200_000));
    let error = ManchesterFormat
        .open(input(&long, &location), sales())
        .await
        .unwrap_err();
    assert_eq!(error.kind(), FormatErrorKind::Limit);
    assert_eq!(error.position().map(|at| at.line()), NonZeroU64::new(3));
}

/// Bytes that can be read only once are not enough for two passes.
#[tokio::test]
async fn a_source_that_is_read_once_is_an_error() {
    let location = shop();
    let input = FormatInput::new(ReadOnce::new(SHOP.as_bytes()), &location, SYNTAX);
    let error = ManchesterFormat.open(input, sales()).await.unwrap_err();
    assert_eq!(error.kind(), FormatErrorKind::NeedsSecondRead);
}

/// A document can be read on another task than the one that opened it.
#[tokio::test]
async fn a_document_can_be_read_on_another_task() {
    let task = tokio::spawn(async {
        let location = shop();
        let opened = ManchesterFormat
            .open(input(SHOP, &location), sales())
            .await
            .unwrap();
        items(opened).await.len()
    });
    assert_eq!(task.await.unwrap(), 5);
}

/// A connection that breaks is not the fault of the document, in the first pass
/// or in the second.
#[tokio::test]
async fn a_source_that_fails_halfway_is_not_a_broken_document() {
    let location = shop();
    let source = |whole| Unreliable {
        text: SHOP.to_owned(),
        whole,
    };
    let first = FormatInput::new(source(0), &location, SYNTAX);
    let error = ManchesterFormat.open(first, sales()).await.unwrap_err();
    assert_eq!(error.kind(), FormatErrorKind::Source, "{error}");

    let second = FormatInput::new(source(1), &location, SYNTAX);
    let opened = ManchesterFormat.open(second, sales()).await.unwrap();
    let items = items(opened).await;
    let error = items.last().unwrap().as_ref().unwrap_err();
    assert_eq!(error.kind(), FormatErrorKind::Source, "{error}");
}
