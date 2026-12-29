//! Comments are counted, and kept with what they belong to on request.

mod outcome;

use outcome::{EVERYTHING, outcome, reader, size};
use owl_manchester_codec::{
    Comment, CommentPlace, DocumentEvent, DocumentLimits, DocumentPosition, EventNumber,
    MemoryBudget, ReadError,
};

fn limits() -> DocumentLimits {
    DocumentLimits {
        token_bytes: size(256),
        prefixes: 40,
    }
}

const fn number(event: u64) -> EventNumber {
    EventNumber::new(event)
}

async fn collect(document: &str, pieces: usize, budget: usize) -> Vec<(CommentPlace, Comment)> {
    let mut reader = reader(document.as_bytes(), pieces, limits())
        .with_memory_budget(MemoryBudget::new(budget))
        .unwrap()
        .with_comments(size(1 << 16));
    let mut comments = Vec::new();
    while reader.next_event().await.unwrap().is_some() {
        comments.extend(reader.take_comments());
    }
    assert_eq!(reader.comments().count(), comments.len() as u64);
    assert_eq!(
        reader.comments().first(),
        comments.first().map(|(_, comment)| comment.position())
    );
    comments
}

/// The place and text of all comments, however the document is divided.
async fn places(document: &str) -> Vec<(CommentPlace, String)> {
    let whole = collect(document, usize::MAX, 1 << 16).await;
    for pieces in [1, 7, 61] {
        assert_eq!(collect(document, pieces, 512).await, whole, "{pieces}");
    }
    let mut from = 0;
    whole
        .into_iter()
        .map(|(place, comment)| {
            let mark = format!("#{}", comment.text());
            let at = from + document[from..].find(&mark).unwrap();
            let position = DocumentPosition::START.after(&document.as_bytes()[..at]);
            assert_eq!(comment.position(), position);
            from = at + mark.len();
            (place, comment.text().to_owned())
        })
        .collect()
}

#[tokio::test]
async fn every_comment_has_its_place() {
    use CommentPlace::{Above, Beside, Start, Within};
    let document = "#licence
Prefix: : <urn:e:> #prefix
#header
Ontology: <urn:o> #beside the header
Annotations: :m #in the annotation
    \"v\", #beside the annotation
    #above the second
    :m \"w\"
#frame

Class: A #declaration
    #clause
    SubClassOf: #in the clause
        p some #in the operand
            B, #operand
        #next operand
        C and (D #in brackets
        or E) #before the frame
#property
ObjectProperty: p
    InverseOf: inverse ( #in the group
        q )
    SubPropertyChain: p o #in the chain
        q #end of the chain
Class: K HasKey: p #in the key
    q #end of the key
DisjointClasses: A, #in the list
    B
#last #still last
#end";
    let expected = [
        (Start, "licence"),
        (Beside(number(0)), "prefix"),
        (Above(number(1)), "header"),
        (Beside(number(1)), "beside the header"),
        (Within(number(2)), "in the annotation"),
        (Beside(number(2)), "beside the annotation"),
        (Above(number(3)), "above the second"),
        (Above(number(4)), "frame"),
        (Beside(number(4)), "declaration"),
        (Above(number(5)), "clause"),
        (Within(number(5)), "in the clause"),
        (Within(number(5)), "in the operand"),
        (Beside(number(5)), "operand"),
        (Above(number(6)), "next operand"),
        (Within(number(6)), "in brackets"),
        (Beside(number(6)), "before the frame"),
        (Above(number(7)), "property"),
        (Within(number(8)), "in the group"),
        (Within(number(9)), "in the chain"),
        (Beside(number(9)), "end of the chain"),
        (Within(number(11)), "in the key"),
        (Beside(number(11)), "end of the key"),
        (Within(number(12)), "in the list"),
        (Above(number(13)), "last #still last"),
        (Above(number(13)), "end"),
    ]
    .map(|(place, text)| (place, text.to_owned()));
    assert_eq!(places(document).await, expected);
    assert_eq!(places(&document.replace('\n', "\r\n")).await, expected);
}

/// The end of a frame has no mark, so the layout tells what the place does not.
#[tokio::test]
async fn a_comment_has_the_white_space_before_it() {
    let document = "Ontology:
Class: A
    SubClassOf: B #beside
    #of the frame

#of the next one
Class: B

\t #of its clause
    DisjointWith: A";
    let expected = [
        ("beside", None, false),
        ("of the frame", Some(4), false),
        ("of the next one", Some(0), true),
        ("of its clause", Some(2), true),
    ];
    let lines = ["\n", "\r\n", "\r"].map(|end| document.replace('\n', end));
    let prefixed = lines.map(|text| format!("Prefix: : <urn:e:> {text}"));
    for (document, pieces) in prefixed.iter().flat_map(|text| [(text, 1), (text, 61)]) {
        let comments = collect(document, pieces, 512).await;
        let found: Vec<_> = comments
            .iter()
            .map(|(_, comment)| {
                (
                    comment.text(),
                    comment.indent(),
                    comment.follows_empty_line(),
                )
            })
            .collect();
        assert_eq!(found, expected, "{document:?}");
        // The place is the same for both comments between the frames.
        assert_eq!(comments[1].0, comments[2].0);
        assert!(matches!(comments[1].0, CommentPlace::Above(_)));
    }
}

#[tokio::test]
async fn comments_change_no_event() {
    let plain = outcome(reader(EVERYTHING.as_bytes(), 61, limits())).await;
    assert_eq!(plain.failure, None);
    // A line that ends in a string cannot take a comment.
    let mut document = String::new();
    let mut inserted = 0;
    for line in EVERYTHING.lines() {
        document.push_str(line);
        if document
            .replace("\\\"", "")
            .matches('"')
            .count()
            .is_multiple_of(2)
        {
            document.push_str(" # comment\n# another\n\n");
            inserted += 2;
        } else {
            document.push('\n');
        }
    }
    let kept = reader(document.as_bytes(), 61, limits()).with_comments(size(1 << 20));
    assert_eq!(outcome(kept).await, plain);
    let before = collect(EVERYTHING, 61, 512).await.len();
    let comments = collect(&document, 61, 512).await;
    // Each comment of the document ends its line, and takes in the one that
    // was put behind it.
    assert!(before > 0);
    assert_eq!(comments.len(), inserted);
    let detached = comments.iter().filter(|(_, comment)| comment.is_detached());
    // Nothing comes after the last one.
    assert_eq!(detached.count(), inserted / 2 - 1);
}

#[tokio::test]
async fn comments_that_nobody_asks_for_are_counted() {
    let document = "\u{feff}#a\nOntology: Class: <urn:A> #b\n SubClassOf: <urn:B> #c";
    let mut reader = reader(document.as_bytes(), 3, limits());
    assert_eq!(reader.comments().count(), 0);
    while reader.next_event().await.unwrap().is_some() {
        assert_eq!(reader.take_comments(), []);
    }
    assert_eq!(reader.comments().count(), 3);
    assert_eq!(reader.comments().first().unwrap().byte_offset(), 3);
}

#[tokio::test]
async fn comments_that_are_held_are_limited() {
    let document = format!("Ontology:\n{}", "#a\n".repeat(100_000));
    let mut endless = reader(document.as_bytes(), 997, limits()).with_comments(size(1000));
    let error = loop {
        match endless.next_event().await {
            Ok(event) => assert_ne!(event, Some(DocumentEvent::End)),
            Err(error) => break error,
        }
    };
    let ReadError::CommentLimit {
        limit: 1000,
        offset,
    } = error.error
    else {
        panic!("{error}");
    };
    let position = DocumentPosition::START.after(&document.as_bytes()[..offset]);
    assert!(offset < 1000 && document[offset..].starts_with('#'));
    assert_eq!(error.position, Some(position));

    // Taking them makes room.
    let document = format!("Ontology: {}", "Class: <urn:A> # comment\n".repeat(1000));
    let mut reader = reader(document.as_bytes(), 997, limits()).with_comments(size(200));
    let mut seen = 0;
    while reader.next_event().await.unwrap().is_some() {
        seen += reader.take_comments().len();
    }
    assert_eq!(seen, 1000);
}
