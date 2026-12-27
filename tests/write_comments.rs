//! Comments that are written come back with the same text and place.

mod outcome;

use outcome::{EVERYTHING, configured, iri, size};
use owl_manchester_codec::{
    Comment, CommentPlace, DocumentEvent, DocumentLimits, DocumentPosition, EventComments,
    EventNumber, ManchesterWriter, RenderError, RenderLimits, WriteError,
};

/// A document read with its comments.
struct Document {
    events: Vec<DocumentEvent>,
    comments: Vec<(CommentPlace, Comment)>,
}

fn comment(text: &str, is_detached: bool) -> Comment {
    Comment::new(text.to_owned(), DocumentPosition::START, is_detached)
}

/// The number of the event that a comment goes with, and whether it is
/// beside it. A comment within an event is written above it.
const fn owner(place: CommentPlace) -> Option<(u64, bool)> {
    match place {
        CommentPlace::Above(event) | CommentPlace::Within(event) => Some((event.get(), false)),
        CommentPlace::Beside(event) => Some((event.get(), true)),
        CommentPlace::Start | CommentPlace::End => None,
    }
}

impl Document {
    /// The comments of one place.
    fn at(&self, is_there: impl Fn(CommentPlace) -> bool) -> Vec<Comment> {
        let there = self.comments.iter().filter(|(place, _)| is_there(*place));
        there.map(|(_, comment)| comment.clone()).collect()
    }

    /// The places and texts as they are after writing.
    fn written(&self) -> Vec<(CommentPlace, String)> {
        let comments = self.comments.iter();
        comments
            .map(|(place, comment)| {
                let place = match *place {
                    CommentPlace::Within(event) => CommentPlace::Above(event),
                    place => place,
                };
                (place, comment.text().to_owned())
            })
            .collect()
    }

    /// The same events, each with two comments above and one beside it, and
    /// two at the start and at the end.
    fn with_comments_everywhere(mut self) -> Self {
        self.comments = vec![
            (CommentPlace::Start, comment(" start", true)),
            (CommentPlace::Start, comment("", false)),
        ];
        for (index, _) in self.events.iter().enumerate() {
            let event = EventNumber::new(index as u64);
            let named = |what: &str| format!(" {what} {index}");
            // Below an empty line, a comment before the first event would be
            // above it, and not at the start.
            let above = [
                comment(&named("above"), index > 0),
                comment(&named("also above"), false),
            ];
            let beside = comment(&named("beside"), index % 3 == 0);
            self.comments
                .extend(above.map(|it| (CommentPlace::Above(event), it)));
            self.comments.push((CommentPlace::Beside(event), beside));
        }
        self
    }
}

impl Document {
    async fn read(text: &str) -> Self {
        let limits = DocumentLimits {
            token_bytes: size(256),
            prefixes: 40,
        };
        let mut reader = configured(text.as_bytes(), limits).with_comments(size(1 << 20));
        let (mut events, mut comments) = (Vec::new(), Vec::new());
        while let Some(event) = reader.next_event().await.unwrap() {
            events.push(event);
            comments.extend(reader.take_comments());
        }
        Self { events, comments }
    }

    async fn write(&self) -> String {
        let mut writer = writer(1 << 16);
        let start = self.at(|place| place == CommentPlace::Start);
        writer.write_comments(&start).await.unwrap();
        for (index, event) in self.events.iter().enumerate() {
            let of = |beside| self.at(|place| owner(place) == Some((index as u64, beside)));
            let comments = EventComments {
                above: &of(false),
                beside: &of(true),
            };
            writer.write_commented(event, comments).await.unwrap();
        }
        String::from_utf8(writer.finish().unwrap()).unwrap()
    }

    /// Write and read this document, and expect the same.
    async fn check(self) -> String {
        let text = self.write().await;
        let again = Self::read(&text).await;
        assert_eq!(again.events, self.events, "{text}");
        assert_eq!(again.written(), self.written(), "{text}");
        text
    }
}

fn writer(output_bytes: usize) -> ManchesterWriter<Vec<u8>> {
    let limits = RenderLimits {
        output_bytes: size(output_bytes),
        iri_bytes: size(300),
        depth: 32,
    };
    let writer = ManchesterWriter::new(Vec::new(), limits).unwrap();
    writer.with_blank_scope(iri("urn:scope"))
}

#[tokio::test]
async fn a_document_keeps_its_comments() {
    let document = "# for all

# above the prefix is still for all
Prefix: : <urn:n#> # beside the prefix
# above the header
Ontology: # within the header
  <urn:o> # beside the header
  # the import
  Import: <urn:i>

  # classes

  # really the class
  Class: :A # new
    # why
    SubClassOf: # within
      :B # beside
    # another item
    , :C
  # a frame
  Class: :B
    # first in its frame
    Annotations: :a \"x\"
  # a rule for all
  DisjointClasses: :A, # also within
    :B
  # last
  # the end";
    let document = Document::read(document).await;
    assert_eq!(document.comments.len(), 20);
    document.check().await;

    for text in [
        "Ontology:",
        "# a\nOntology:",
        "# a\n\n# b\nOntology: #c\n#d",
    ] {
        Document::read(text).await.check().await;
    }
}

#[tokio::test]
async fn every_event_can_have_comments() {
    let mut document = Document::read(EVERYTHING).await.with_comments_everywhere();
    let last = document.events.len() - 1;
    // Nothing is written for the end, so no comment is beside it. Those above
    // the first prefix belong to the document.
    let end = CommentPlace::Beside(EventNumber::new(last as u64));
    document.comments.retain(|(place, _)| *place != end);
    for (place, _) in &mut document.comments {
        if *place == CommentPlace::Above(EventNumber::new(0)) {
            *place = CommentPlace::Start;
        }
    }
    document.check().await;
}

#[tokio::test]
async fn the_layout_is_known() {
    let document = Document::read(
        "Prefix: : <urn:n#> Ontology: <urn:o> Class: :A SubClassOf: :B Class: :B SubClassOf: :C",
    )
    .await;
    let mut writer = writer(256);
    writer
        .write_event(&document.events[0])
        .await
        .expect("a prefix");
    let own = [comment("a", true), comment("b\nc", false)];
    for event in &document.events[1..] {
        let beside = [comment("d", false), comment("e", true)];
        let comments = EventComments {
            above: &own,
            beside: &beside[..usize::from(!matches!(event, DocumentEvent::End))],
        };
        writer.write_commented(event, comments).await.unwrap();
    }
    writer.write_comments(&[comment("f", false)]).await.unwrap();
    let text = String::from_utf8(writer.finish().unwrap()).unwrap();
    let above = "#a\n\n#b\n#c\n";
    let inner = "    #a\n\n    #b\n    #c\n";
    assert_eq!(
        text,
        format!(
            "Prefix: : <urn:n#>\n{above}Ontology: <urn:o> #d\n\
             \n{above}Class: :A #d\n{inner}    SubClassOf: :B #d\n\
             \n{above}Class: :B #d\n{inner}    SubClassOf: :C #d\n\
             {above}#f\n"
        )
    );
}

#[tokio::test]
async fn there_is_one_empty_line_before_a_frame() {
    let document = Document::read("Ontology: Class: <urn:A> Class: <urn:B>").await;
    let mut writer = writer(256);
    writer.write_comments(&[comment("a", false)]).await.unwrap();
    let detached = [comment("b", true)];
    for event in &document.events {
        let comments = EventComments {
            above: &[],
            beside: &detached,
        };
        writer.write_commented(event, comments).await.unwrap();
    }
    let text = String::from_utf8(writer.finish().unwrap()).unwrap();
    let expected = "#a\n\nOntology: #b\n\nClass: <urn:A> #b\n\nClass: <urn:B> #b\n\n#b\n\n";
    assert_eq!(text, expected);
}

#[tokio::test]
async fn a_refused_event_leaves_no_comment() {
    let document = Document::read("Ontology: Class: <urn:A>").await;
    let [header, class, _] = document.events.as_slice() else {
        panic!("three events")
    };
    let mut writer = writer(24);
    let comments = [comment("1234567", false)];
    let above = EventComments {
        above: &comments,
        beside: &[],
    };
    let error = writer.write_commented(class, above).await;
    assert!(matches!(error, Err(WriteError::OutOfOrder { .. })));
    let more = EventComments {
        above: &comments,
        beside: &comments,
    };
    let limit = |result| {
        matches!(
            result,
            Err(WriteError::Render(RenderError::OutputLimit { limit: 24 }))
        )
    };
    assert!(limit(writer.write_commented(header, more).await));
    let long = [comment(&"1".repeat(24), false)];
    assert!(limit(writer.write_comments(&long).await));
    writer.write_commented(header, above).await.unwrap();
    // The refused frame is not open.
    assert!(limit(writer.write_commented(class, above).await));
    writer.write_event(class).await.unwrap();
    writer.write_event(&DocumentEvent::End).await.unwrap();
    let text = String::from_utf8(writer.finish().unwrap()).unwrap();
    assert_eq!(text, "#1234567\nOntology:\n\nClass: <urn:A>\n");
}

#[tokio::test]
async fn an_empty_line_is_written_once() {
    let document =
        Document::read("Ontology: Class: <urn:A> SubClassOf: <urn:B> Class: <urn:B>").await;
    let mut writer = writer(1 << 10);
    // The document starts here.
    writer.write_empty_line().await.unwrap();
    writer.write_comments(&[comment("a", false)]).await.unwrap();
    writer.write_empty_line().await.unwrap();
    let detached = [comment("b", true)];
    for event in &document.events {
        let comments = EventComments {
            above: &[],
            beside: &detached[..usize::from(matches!(event, DocumentEvent::Ontology(_)))],
        };
        writer.write_commented(event, comments).await.unwrap();
        writer.write_empty_line().await.unwrap();
        writer.write_empty_line().await.unwrap();
    }
    writer.write_comments(&detached).await.unwrap();
    writer.write_empty_line().await.unwrap();
    let text = String::from_utf8(writer.finish().unwrap()).unwrap();
    assert_eq!(
        text,
        "#a\n\nOntology: #b\n\nClass: <urn:A>\n\n    SubClassOf: <urn:B>\n\nClass: <urn:B>\n\n#b\n\n"
    );
    let again = Document::read(&text).await;
    assert_eq!(again.events, document.events);
}
