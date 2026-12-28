//! Where reading failed, whatever the reads of the source.

mod outcome;

use std::error::Error;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use outcome::{configured, outcome, same_outcome, size};
use owl_manchester_codec::{
    DocumentLimits, DocumentPosition, ManchesterReader, ParseError, ReadError, ReadFailure,
    WriteError,
};
use owl_structural_model::StructuralModelError;
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};

const HEAD: &str = "Prefix: : <urn:e:>\r\nOntology: <urn:o>\n";

fn limits() -> DocumentLimits {
    DocumentLimits {
        token_bytes: size(700),
        prefixes: 2,
    }
}

/// The error of `marked` without its `§`, which must be where it is placed.
async fn failure_at_mark(marked: &str) -> String {
    let (before, after) = marked.split_once('§').expect("a mark");
    let document = format!("{before}{after}");
    let seen = same_outcome(document.as_bytes(), limits(), |reader| {
        reader.with_axiom_operand_limit(size(256))
    })
    .await;
    let (error, position) = seen
        .failure
        .unwrap_or_else(|| panic!("no error in {marked}"));
    let expected = DocumentPosition::START.after(before.as_bytes());
    assert_eq!(position, expected, "{error} in {marked}");
    error
}

#[tokio::test]
async fn the_position_is_the_place_of_the_error() {
    let filler = "# é\nClass: A Annotations: rdfs:label \"two\nlines\"\n\
                  SubClassOf: B,\n p some (B\n or C)\n";
    let long = "x".repeat(701);
    for (case, error) in [
        ("Class: A\n §;", "Syntax"),
        ("Class: A\n §Domain: B", "Syntax"),
        ("Class: §;", "Syntax"),
        ("Class:\n §x:B", "UnknownPrefix"),
        ("Class: A SubClassOf: §x:B", "ClassExpression"),
        (
            "Class: A SubClassOf: B,\n B or\n (B and §)",
            "ClassExpression",
        ),
        (
            "Class: A SubClassOf: p some\n\n (B or\n §;)",
            "ClassExpression",
        ),
        ("Class: A SubClassOf: (B\n and C§]", "Syntax"),
        ("Class: A SubClassOf: (B\n and C\n§", "Syntax"),
        ("Class: A SubClassOf: B\n and\n§", "ClassExpression"),
        ("Class: A SubClassOf: B §C\n\n Class: B", "ClassExpression"),
        (
            "Class: A DisjointUnionOf: B,§\n Annotations: :m\n 1 C",
            "Syntax",
        ),
        ("Class: A\n §DisjointUnionOf:\n B\n Class: C", "Syntax"),
        ("Class: A\n §HasKey:\n Class: C", "Syntax"),
        ("Class: A HasKey: p\n §;", "Syntax"),
        ("Datatype: D EquivalentTo: integer\n§, integer", "Syntax"),
        ("Datatype: D EquivalentTo: integer[\n§wrong 1]", "DataRange"),
        ("Datatype: D EquivalentTo: D\n §EquivalentTo: D", "Syntax"),
        ("Individual: i Facts: p\n \"v\"^^§\n :t", "Syntax"),
        ("Individual: i Facts: p\n \"v\"^^§rdf:langString", "Syntax"),
        ("Individual: i Facts: d \"v\"§@toolonglanguage", "Syntax"),
        ("Individual: i\nFacts:§", "Syntax"),
        ("ObjectProperty: p\n §SubPropertyChain:\n q", "Syntax"),
        (
            "ObjectProperty: p SubPropertyChain:\n q o§\n Annotations: :m 1 q",
            "Syntax",
        ),
        (
            "Class: A SubClassOf: B\n§Import: <urn:i>",
            "ClassExpression",
        ),
    ] {
        for fill in [0, 1, 40] {
            let filler = filler.repeat(fill);
            let seen = failure_at_mark(&format!("{HEAD}{filler}{case}")).await;
            assert!(seen.starts_with(error), "{seen} in {case}");
        }
    }
    for token in [
        format!("<urn:{long}>"),
        format!(":{long}"),
        format!("\"{long}\n\""),
        format!("#{long}\n"),
    ] {
        let seen =
            failure_at_mark(&format!("{HEAD}\n Class: A SubClassOf: p some\n §{token}")).await;
        assert!(seen.starts_with("TokenLimit"), "{seen}");
    }
}

#[tokio::test]
async fn a_scalar_cut_by_a_read_is_judged_whole() {
    for token in [&b"@en"[..], b"@en-GB", b"^^:t", b"^^_:a", b"^^12"] {
        for bytes in [
            &b"\xc3("[..],
            b"\xc3\x97",
            b"\xe2\x82 ",
            b"\xf0\x9f\x98\x80",
        ] {
            let start = format!("{HEAD}Class: A Annotations: :p \"v\"");
            let document = [start.as_bytes(), token, bytes, b" "].concat();
            same_outcome(&document, limits(), |reader| reader).await;
        }
    }
}

#[tokio::test]
async fn header_errors_have_a_position() {
    for (marked, error) in [
        ("\n§", "Syntax"),
        ("\n§Class: A", "Syntax"),
        ("Prefix: §a:b <urn:x>", "PrefixDeclaration"),
        (
            "Prefix:\n§owl: # not this one\n\n<urn:x>",
            "PrefixDeclaration",
        ),
        (
            "Prefix: a: <urn:a>\nPrefix: §a:\n<urn:b>",
            "PrefixDeclaration",
        ),
        (
            "Prefix: a: <urn:a>\nPrefix: b: <urn:b>\nPrefix: §c: <urn:c>",
            "PrefixLimit",
        ),
        ("Prefix: a:\n§<a>", "Syntax"),
        ("Ontology:\n §x:o", "UnknownPrefix"),
    ] {
        let seen = failure_at_mark(marked).await;
        assert!(seen.starts_with(error), "{seen} in {marked}");
    }
}

#[tokio::test]
async fn an_operand_limit_is_reported_at_its_start() {
    let many = "B\nor\n".repeat(400);
    let blank = "\n".repeat(5000);
    for case in [
        format!("§ {many}C"),
        format!("§ B or{blank}C"),
        format!("§ B or{blank}# comment\nC"),
    ] {
        let seen = failure_at_mark(&format!("{HEAD}Class: A SubClassOf:\n B,{case}")).await;
        assert!(seen.contains("InputLimit"), "{seen}");
    }
    // A comment is limited like any other token, wherever it starts.
    let comment = format!("B or{blank}§#{}\nC", "x".repeat(701));
    let seen = failure_at_mark(&format!("{HEAD}Class: A SubClassOf: {comment}")).await;
    assert!(seen.starts_with("TokenLimit"), "{seen}");
    // The clause is far behind when its last operand is one too many.
    let members = format!("# line\nB{},", &blank[..100]).repeat(256);
    let seen = failure_at_mark(&format!("{HEAD}\n§DisjointClasses: {members} C")).await;
    assert!(seen.starts_with("AxiomOperandLimit"), "{seen}");
}

#[tokio::test]
async fn a_token_may_be_as_long_as_the_limit() {
    let name = "x".repeat(limits().token_bytes.get() - "urn:e:".len());
    let document = format!("{HEAD}Class: {name} Annotations: {name} 1");
    let seen = same_outcome(document.as_bytes(), limits(), |reader| reader).await;
    assert_eq!(seen.failure, None);
}

#[tokio::test]
async fn an_unlimited_token_limit_is_no_overflow() {
    let limits = DocumentLimits {
        token_bytes: size(usize::MAX),
        prefixes: usize::MAX,
    };
    let document = format!("{HEAD}Class: A Annotations: {} 1", "x".repeat(2000));
    let seen = same_outcome(document.as_bytes(), limits, |reader| {
        reader.with_event_bytes_limit(size(usize::MAX))
    })
    .await;
    assert_eq!(seen.failure, None);
    assert_eq!(seen.events.len(), 5);
}

struct Broken;

impl AsyncRead for Broken {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        _: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Poll::Ready(Err(io::Error::other("lost")))
    }
}

#[tokio::test]
async fn a_failed_source_has_no_position() {
    let source = HEAD.as_bytes().chain(Broken);
    let mut reader = configured(source, limits());
    let error = loop {
        match reader.next_event().await {
            Ok(event) => assert!(event.is_some()),
            Err(error) => break error,
        }
    };
    assert!(matches!(error.error, ReadError::Io(_)));
    assert_eq!(error.position, None);
    assert_eq!(chain(&error), "Manchester input failed: lost");
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::Stopped,
            position: None,
        })
    ));
}

#[tokio::test]
async fn a_reader_in_reused_buffers_starts_at_line_one() {
    let first = ManchesterReader::new("\n\n;".as_bytes(), limits());
    assert_eq!(outcome(first).await.failure.unwrap().1.line().get(), 3);
    let mut reader = ManchesterReader::new("\n\n;".as_bytes(), limits());
    assert!(reader.next_event().await.is_err());
    let second = ManchesterReader::with_buffers(";".as_bytes(), limits(), reader.into_buffers());
    let place = outcome(second).await.failure.unwrap().1;
    assert_eq!(place, DocumentPosition::START);
}

/// The error of the first call that fails.
async fn failure(document: &str) -> ReadFailure {
    let mut reader = configured(document.as_bytes(), limits()).with_axiom_operand_limit(size(2));
    loop {
        match reader.next_event().await {
            Ok(event) => assert!(event.is_some(), "accepted {document}"),
            Err(failure) => return failure,
        }
    }
}

#[tokio::test]
async fn the_text_names_the_place_once() {
    for (rest, text) in [
        (
            "Class: A\n Domain: B",
            "line 4, byte 48: expected frame clause, ontology frame, or end of document",
        ),
        // The place is in the operand, not at its start.
        (
            "Class: A SubClassOf: p some\n (B or )",
            "line 4, byte 73: class operand: expected ",
        ),
        // Reading stopped two lines after the place that is reported.
        (
            "DisjointClasses: A,\n B,\n C",
            "line 3, byte 38: construct exceeds 2 operands",
        ),
    ] {
        let failure = failure(&format!("{HEAD}{rest}")).await;
        let seen = failure.to_string();
        assert!(seen.starts_with(text), "{seen}");
        assert_eq!(seen.matches("byte").count(), 1, "{seen}");
        assert_eq!(chain(&failure), seen);
    }
}

/// The text of an error and of everything below it.
fn chain(error: &dyn Error) -> String {
    let below = std::iter::successors(error.source(), |&error| error.source());
    below.fold(error.to_string(), |text, error| format!("{text}: {error}"))
}

/// A failure of the source that has a cause of its own.
#[derive(Debug)]
struct Lost(io::Error);

impl std::fmt::Display for Lost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("lost")
    }
}

impl Error for Lost {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.0)
    }
}

#[test]
fn a_printed_chain_has_every_reason_once() {
    let io = || io::Error::other(Lost(io::Error::other("cable")));
    let failure = ReadFailure {
        position: None,
        error: ReadError::Io(io()),
    };
    assert_eq!(chain(&failure), "Manchester input failed: lost: cable");
    assert_eq!(
        chain(&WriteError::Io(io())),
        "Manchester output failed: lost: cable"
    );
    let structure = ParseError::Structure(StructuralModelError::Empty { kind: "IRI" });
    assert_eq!(chain(&structure), structure.to_string());
}
