//! An error about a name has the name, and its text a limited part of it.

mod outcome;

use iri_rfc3987::Iri;
use outcome::{iri, size};
use owl_manchester_codec::{
    DocumentLimits, Limits, ManchesterReader, Name, NameRole, ParseError, ReadError, ReportedName,
    parse_class_expression,
};

const HEAD: &str = "Prefix: ex: <http://example.org/>\nPrefix: : <http://example.org/own#>\n\
                    Ontology:\n";

fn limits() -> Limits {
    Limits {
        input_bytes: size(1 << 16),
        iri_bytes: size(1 << 14),
        depth: 32,
    }
}

/// The error of a document in which `both` is an object and a data property,
/// `object` an object property, and nothing else is known.
async fn failure(body: &str) -> ReadError {
    let document = format!("{HEAD}{body}");
    let document_limits = DocumentLimits {
        token_bytes: size(1 << 14),
        prefixes: 4,
    };
    let known = |iri: &Iri<String>, role| {
        iri.as_str().ends_with("both")
            || (role == NameRole::ObjectProperty && iri.as_str().ends_with("object"))
    };
    let mut reader = ManchesterReader::new(document.as_bytes(), document_limits)
        .with_class_expressions(limits(), None, known);
    loop {
        match reader.next_event().await {
            Ok(Some(_)) => {}
            Ok(None) => panic!("no error in {body}"),
            Err(failure) => return failure.error,
        }
    }
}

#[tokio::test]
async fn the_error_has_the_full_iri_of_the_property() {
    for (written, full) in [
        ("ex:weight", "http://example.org/weight"),
        ("weight", "http://example.org/own#weight"),
        (":weight", "http://example.org/own#weight"),
        ("<urn:weight>", "urn:weight"),
        ("rdfs:label", "http://www.w3.org/2000/01/rdf-schema#label"),
    ] {
        let body = format!("Class: ex:Pot\n SubClassOf: ex:A and ({written} some ex:B)");
        let error = failure(&body).await;
        let ReadError::ClassExpression {
            error: ParseError::UnresolvedProperty { property, .. },
            ..
        } = &error
        else {
            panic!("{error:?}");
        };
        assert_eq!(**property, ReportedName::Iri(iri(full)), "{written}");
        assert_eq!(property.iri(), Some(&iri(full)));
        assert!(error.to_string().contains(&format!("<{full}>")), "{error}");
    }
}

#[tokio::test]
async fn a_property_of_both_kinds_is_named_too() {
    let error = failure("Class: ex:Pot\n SubClassOf: ex:both some ex:B").await;
    let ReadError::ClassExpression {
        error: ParseError::AmbiguousProperty { property, .. },
        ..
    } = &error
    else {
        panic!("{error:?}");
    };
    assert_eq!(property.iri(), Some(&iri("http://example.org/both")));

    let error = failure("Class: ex:Pot\n HasKey: ex:both").await;
    let ReadError::AmbiguousPropertyRole { property, offset } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(property.iri(), Some(&iri("http://example.org/both")));
    assert_eq!(*offset, HEAD.len() + "Class: ex:Pot\n HasKey: ".len());

    let error = failure("Class: ex:Pot\n HasKey: ex:none").await;
    let ReadError::UnresolvedPropertyRole { property, .. } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(property.iri(), Some(&iri("http://example.org/none")));
}

#[tokio::test]
async fn a_name_without_a_declared_prefix_stays_as_written() {
    let error = failure("Class: ex:Pot\n SubClassOf: ex:object some no:B").await;
    let ReadError::ClassExpression {
        error: ParseError::Unresolved { name, role, .. },
        ..
    } = &error
    else {
        panic!("{error:?}");
    };
    assert_eq!(**name, ReportedName::Written("no:B".to_owned()));
    assert_eq!((name.iri(), *role), (None, NameRole::Class));
}

#[test]
fn an_expression_has_only_the_names_of_its_resolver() {
    for (input, name) in [
        ("weight some A", ReportedName::Written("weight".to_owned())),
        (
            "ex:weight some A",
            ReportedName::Written("ex:weight".to_owned()),
        ),
        ("<urn:p> some A", ReportedName::Iri(iri("urn:p"))),
        (
            "owl:topObjectProperty some A",
            ReportedName::Iri(iri("http://www.w3.org/2002/07/owl#topObjectProperty")),
        ),
    ] {
        let error = parse_class_expression(input, limits(), |_: Name<'_>, _| None).unwrap_err();
        let ParseError::UnresolvedProperty { property, offset } = error else {
            panic!("{error:?}");
        };
        assert_eq!((*property, offset), (name, 0), "{input}");
    }
}

#[test]
fn the_text_has_the_start_and_the_end_of_a_long_name() {
    for letter in ["x", "é", "😀"] {
        let name = |middle: usize| format!("{}{}", letter.repeat(100 + middle), "z".repeat(60));
        // 160 characters are written whole.
        let whole = ReportedName::Written(name(0));
        assert_eq!(whole.to_string(), name(0));
        for middle in [1, 2, 5000] {
            let long = ReportedName::Written(name(middle));
            let text = format!("{}…{}", letter.repeat(100), "z".repeat(60));
            assert_eq!(long.to_string(), text);
            assert_eq!(long, ReportedName::Written(name(middle)));
        }
    }
    let long = format!("urn:{}", "a".repeat(10_000));
    let input = format!("<{long}> some A");
    let error = parse_class_expression(&input, limits(), |_: Name<'_>, _| None).unwrap_err();
    assert!(error.to_string().chars().count() < 260, "{error}");
    let ParseError::UnresolvedProperty { property, .. } = error else {
        panic!("{error:?}");
    };
    assert_eq!(property.iri().unwrap().as_str(), long);
}

/// The name is on the heap, so a parser that returns this error at each level
/// of nesting needs no more stack than before.
#[test]
fn the_error_did_not_grow() {
    assert!(size_of::<ReportedName>() > 2 * size_of::<usize>());
    assert!(
        size_of::<ParseError>() <= size_of::<owl_structural_model::StructuralModelError>() + 16
    );
}
