//! What an error tells to write, and the place that it is about.

mod outcome;

use outcome::{iri, reader, same_outcome, size};
use owl_manchester_codec::{
    DocumentLimits, DocumentPosition, Limits, ParseError, ReadError, WriteError,
    parse_class_expression,
};

const HEAD: &str = "Prefix: : <urn:e:>\nOntology: <urn:o>\n";

fn limits() -> DocumentLimits {
    DocumentLimits {
        token_bytes: size(2000),
        prefixes: 9,
    }
}

/// The text of the error of `marked` without its `§`, which must be where the
/// error is, however the source divides the document. The first pass gives the
/// same error if `is_seen_first`.
async fn message(marked: &str, is_seen_first: bool) -> String {
    let (before, after) = marked.split_once('§').expect("a mark");
    let document = format!("{before}{after}");
    let place = DocumentPosition::START.after(before.as_bytes());
    let seen = same_outcome(document.as_bytes(), limits(), |reader| reader).await;
    let (_, position) = seen
        .failure
        .unwrap_or_else(|| panic!("no error in {marked}"));
    assert_eq!(position, place, "{marked}");
    for pieces in [1, 7, 4096] {
        let summary = reader(document.as_bytes(), pieces, limits())
            .summary(size(1 << 20))
            .await;
        match summary {
            Ok(_) => assert!(!is_seen_first, "{marked}"),
            Err(failure) => {
                assert!(is_seen_first, "{failure} in {marked}");
                assert_eq!(failure.position, Some(place), "{marked}");
            }
        }
    }
    let mut whole = reader(document.as_bytes(), 4096, limits());
    loop {
        match whole.next_event().await {
            Ok(event) => assert!(event.is_some(), "{marked}"),
            Err(failure) => return failure.error.to_string(),
        }
    }
}

#[tokio::test]
async fn a_bracket_in_an_iri_is_written_with_percent() {
    for (body, expected) in [
        ("Class: <http://e.x/?a=§[b]>", ("[", "%5B")),
        ("Class: <http://e.x/b§]>", ("]", "%5D")),
        ("Class: <urn:§{b}>", ("{", "%7B")),
        ("Class: A Annotations: :see <http://e.x/é#§|>", ("|", "%7C")),
        // In an operand the place is counted from its start.
        (
            "Class: A SubClassOf: B and\n <http://[::1]/§^>",
            ("^", "%5E"),
        ),
    ] {
        let text = message(&format!("{HEAD}{body}"), true).await;
        let (character, written) = expected;
        let said = format!("`{character}` is not allowed in an IRI here; write `{written}`");
        assert!(text.ends_with(&said), "{text}");
    }
}

/// Where another fault is there too, or `>` may be missing, there is no advice.
#[tokio::test]
async fn an_iri_with_another_fault_has_no_advice() {
    for body in [
        "Class: §<http://e.x/[a b]>",
        "Class: §<http://e.x/a\n Class: B[1]>",
        "Class: §<http://[e.x/a>",
        "Class: §<no-scheme[>",
        "Class: §<http://e.x/a\\u005B>",
    ] {
        let text = message(&format!("{HEAD}{body}"), true).await;
        assert_eq!(text, "expected absolute RFC 3987 IRI", "{body}");
    }
}

#[tokio::test]
async fn a_string_has_two_escapes() {
    let only = r#"is not allowed in a string; only `\"` and `\\` are allowed"#;
    for (string, start) in [
        (r#""one§\ntwo""#, r"`\n` "),
        (r#""\\ \" and é§\t""#, r"`\t` "),
        ("\"one\ntwo§\\é\"", r"`\é` "),
        ("\"one§\\\ntwo\"", "a backslash before U+000A "),
    ] {
        for body in [
            format!("Class: A Annotations: :note {string}"),
            format!("Class: A SubClassOf: d value {string}"),
        ] {
            let text = message(&format!("{HEAD}{body}"), true).await;
            assert!(text.ends_with(&format!("{start}{only}")), "{text}");
        }
    }
}

#[tokio::test]
async fn a_keyword_is_written_with_a_colon_to_be_a_name() {
    let keyword_only = "is a keyword";
    // Who writes an operator may well mean it.
    let operator = "cannot stand here";
    for (body, keyword, reason, is_seen_first) in [
        ("Class: §o", "o", keyword_only, true),
        ("Class: A Annotations: §some \"x\"", "some", operator, false),
        ("Class: A SubClassOf: B and §o", "o", keyword_only, false),
        (
            "Class: A SubClassOf: p some §value",
            "value",
            operator,
            false,
        ),
        ("Individual: i SameAs: §min", "min", operator, false),
    ] {
        let text = message(&format!("{HEAD}{body}"), is_seen_first).await;
        let said = format!("`{keyword}` {reason}; for a name, write `:{keyword}`");
        assert!(text.ends_with(&said), "{text}");
        // What it tells to write is right.
        let repaired = format!("{HEAD}{}", body.replace('§', ":"));
        let repaired = same_outcome(repaired.as_bytes(), limits(), |reader| reader).await;
        assert_eq!(repaired.failure, None, "{body}");
    }
    let text = message(&format!("{HEAD}DataProperty: §inverse (:d)"), true).await;
    assert_eq!(
        text,
        "`inverse` cannot stand here; for a name, write `:inverse`"
    );
    // Such a word cannot be meant as a name.
    let text = message(&format!("{HEAD}Class: A Annotations: §Class: B"), false).await;
    assert_eq!(text, "expected Manchester IRI");
}

#[tokio::test]
async fn a_standard_prefix_keeps_its_namespace() {
    let text = message("Prefix: §xsd: <http://e.x/>\nOntology:", true).await;
    assert_eq!(
        text,
        "prefix `xsd:` always stands for <http://www.w3.org/2001/XMLSchema#> and cannot be \
         declared for <http://e.x/>"
    );
    let same = "Prefix: xsd: <http://www.w3.org/2001/XMLSchema#>\nOntology:";
    let seen = same_outcome(same.as_bytes(), limits(), |reader| reader).await;
    assert_eq!(seen.failure, None);
}

/// The field has the whole namespace, and the text a limited part of it.
#[tokio::test]
async fn a_long_namespace_is_cut_in_the_text() {
    let namespace = format!("urn:{}", "x".repeat(1000));
    let document = format!("Prefix: owl: <{namespace}> Ontology:");
    let error = reader(document.as_bytes(), 4096, limits())
        .next_event()
        .await
        .unwrap_err()
        .error;
    assert!(error.to_string().len() < 400, "{error}");
    let ReadError::StandardPrefix {
        namespace: kept, ..
    } = &error
    else {
        panic!("{error:?}");
    };
    assert_eq!(kept.iri(), Some(&iri(&namespace)));

    let error = WriteError::StandardPrefix {
        name: "owl".to_owned(),
        namespace: Box::new(iri(&namespace)),
        standard: "http://www.w3.org/2002/07/owl#",
    };
    let text = error.to_string();
    assert!(text.len() < 400 && text.contains('…'), "{text}");
}

#[tokio::test]
async fn a_prefix_comes_before_the_ontology() {
    for body in [
        "§Prefix: x: <urn:x:>",
        "Import: <urn:i> §Prefix: x: <urn:x:>",
        "Annotations: :note \"n\" §Prefix: x: <urn:x:>",
        "Class: A §Prefix: x: <urn:x:> Class: x:B",
        "ObjectProperty: p\n DisjointClasses: A, B\n §Prefix: x: <urn:x:>",
    ] {
        let text = message(&format!("{HEAD}{body}"), true).await;
        assert_eq!(text, "expected every `Prefix:` before `Ontology:`");
    }
}

/// An editor that reads one expression gets the same.
#[test]
fn an_expression_has_the_same_messages() {
    let limits = Limits {
        input_bytes: size(1 << 10),
        iri_bytes: size(1 << 10),
        depth: 9,
    };
    let error =
        |text: &str| parse_class_expression(text, limits, |_, _| Some(iri("urn:n"))).unwrap_err();
    let refused = error("B and o");
    assert!(
        matches!(&refused, ParseError::KeywordAsName { keyword, offset: 6 } if keyword == "o"),
        "{refused:?}"
    );
    let refused = error("B and <urn:a[>");
    assert!(
        matches!(
            refused,
            ParseError::IriCharacter {
                character: '[',
                offset: 12
            }
        ),
        "{refused:?}"
    );
    let refused = error(r#"d value "é\n""#);
    assert!(
        matches!(
            refused,
            ParseError::StringEscape {
                character: 'n',
                offset: 11
            }
        ),
        "{refused:?}"
    );
}
