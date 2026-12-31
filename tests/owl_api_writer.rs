//! The forms of the OWL API, as the writer writes them and other programs read
//! them. `owl_api/opens.txt` has the texts.

mod outcome;

use outcome::{iri, size};
use owl_manchester_codec::{
    DocumentEvent, DocumentLimits, Limits, ManchesterReader, ManchesterWriter, ReadError,
    ReadFailure, RenderLimits, WriteError,
};
use owl_structural_model::{Axiom, ClassExpression, Entity, ObjectPropertyExpression, OntologyId};

const OPENS: &str = include_str!("owl_api/opens.txt");

const TOP: &str = "Prefix: ex: <http://example.org/>
Prefix: rdfs: <http://www.w3.org/2000/01/rdf-schema#>
Prefix: xsd: <http://www.w3.org/2001/XMLSchema#>
Ontology:
";

/// The names in the texts that are not new there.
const FRAMES: &str = "
Class: ex:A

Class: ex:B

Class: ex:C

ObjectProperty: ex:p

ObjectProperty: ex:q

DataProperty: ex:d

AnnotationProperty: ex:n

Individual: ex:i
";

/// The line width at which the texts with several lines are written.
const WIDTH: usize = 40;

/// How the writer comes to a text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// With both options.
    Written,
    /// Without commas in keys.
    Spaces,
    /// With a line width.
    Lines,
    /// Two frames, of which only the second has no annotations.
    Declared,
    /// Never.
    Other,
}

/// A text of the file.
struct Text {
    kind: Kind,
    /// Whether the OWL API 4.5.29 and 5.5.1 open it.
    opens: bool,
    frames: String,
}

impl Text {
    fn all() -> Vec<Self> {
        let mut texts = Vec::new();
        for record in OPENS.split("\n= ").skip(1) {
            let (head, rest) = record.split_once('\n').unwrap();
            let (frames, _) = rest.split_once("\n- ").unwrap();
            let (kind, versions) = head.split_once(": ").unwrap();
            let kind = match kind {
                "written" => Kind::Written,
                "spaces" => Kind::Spaces,
                "lines" => Kind::Lines,
                "declared" => Kind::Declared,
                "other" => Kind::Other,
                _ => panic!("{head}"),
            };
            // No text is read by one of them alone.
            let opens = versions.contains("4.5.29");
            assert_eq!(opens, versions.contains("5.5.1"), "{head}: {frames}");
            let frames = frames.to_owned();
            texts.push(Self {
                kind,
                opens,
                frames,
            });
        }
        texts
    }

    /// The document that was given to the OWL API.
    fn document(&self) -> String {
        format!("{TOP}\n{}\n{FRAMES}", self.frames)
    }
}

fn limits() -> DocumentLimits {
    DocumentLimits {
        token_bytes: size(1 << 16),
        prefixes: 16,
    }
}

/// Read a document in two passes, with the forms of the OWL API or without.
async fn read(document: &str, with_forms: bool) -> Result<Vec<DocumentEvent>, ReadFailure> {
    let reader = || {
        let reader = ManchesterReader::new(document.as_bytes(), limits());
        if with_forms {
            reader.with_owl_api_forms(|_| ())
        } else {
            reader
        }
    };
    let declared = reader().declared_properties(size(1 << 16)).await?;
    let expressions = Limits {
        input_bytes: size(1 << 16),
        iri_bytes: size(256),
        depth: 32,
    };
    let mut reader = reader().with_declared_properties(expressions, Some(iri("urn:s")), declared);
    let mut events = Vec::new();
    while let Some(event) = reader.next_event().await? {
        events.push(event);
    }
    Ok(events)
}

fn plain_writer() -> ManchesterWriter<Vec<u8>> {
    let limits = RenderLimits {
        output_bytes: size(1 << 12),
        iri_bytes: size(256),
        depth: 32,
    };
    ManchesterWriter::new(Vec::new(), limits)
        .unwrap()
        .with_blank_scope(iri("urn:s"))
        .with_short_numbers()
}

/// The writer that comes to a text of this kind.
fn writer(kind: Kind) -> ManchesterWriter<Vec<u8>> {
    let writer = plain_writer().with_owl_api_forms();
    match kind {
        Kind::Spaces => writer,
        Kind::Lines => writer.with_commas_in_keys().with_line_width(size(WIDTH)),
        _ => writer.with_commas_in_keys(),
    }
}

async fn write(mut writer: ManchesterWriter<Vec<u8>>, events: &[DocumentEvent]) -> String {
    for event in events {
        writer.write_event(event).await.unwrap();
    }
    String::from_utf8(writer.finish().unwrap()).unwrap()
}

fn axioms(events: &[DocumentEvent]) -> impl Iterator<Item = &Axiom> {
    events.iter().filter_map(|event| match event {
        DocumentEvent::Axiom(axiom) => Some(&**axiom),
        _ => None,
    })
}

fn document(axioms: Vec<Axiom>) -> Vec<DocumentEvent> {
    let prefix = DocumentEvent::Prefix {
        name: "ex".to_owned(),
        namespace: iri("http://example.org/"),
    };
    let mut events = vec![prefix, DocumentEvent::Ontology(OntologyId::anonymous())];
    events.extend(axioms.into_iter().map(|it| DocumentEvent::Axiom(it.into())));
    events.push(DocumentEvent::End);
    events
}

fn class(name: &str) -> ClassExpression {
    ClassExpression::named(iri(&format!("http://example.org/{name}")))
}

fn some(property: &str, filler: ClassExpression) -> ClassExpression {
    let property = iri(&format!("http://example.org/{property}"));
    ClassExpression::object_some_values_from(ObjectPropertyExpression::named(property), filler)
}

#[tokio::test]
async fn every_form_is_written_and_reads_back_to_the_same_axioms() {
    let texts = Text::all();
    assert!(texts.len() > 50);
    for text in texts {
        let document = text.document();
        let events = read(&document, true).await.unwrap();
        let written = write(writer(text.kind), &events).await;
        if text.kind == Kind::Other {
            assert_ne!(written, document);
        } else {
            assert_eq!(written, document);
        }
        assert_eq!(read(&written, true).await.unwrap(), events, "{written}");
    }
}

/// A reader without the option says that it does not read a form, or reads the
/// same axioms. It never reads others.
#[tokio::test]
async fn without_the_option_the_reader_refuses_or_reads_the_same() {
    let (mut refused, mut same) = (0, 0);
    for text in Text::all() {
        let events = read(&text.document(), true).await.unwrap();
        let written = write(writer(text.kind), &events).await;
        match read(&written, false).await {
            Ok(found) => {
                assert_eq!(found, events, "{written}");
                same += 1;
            }
            Err(failure) => {
                let is_form = matches!(failure.error, ReadError::OwlApiForm { .. });
                assert!(is_form, "{failure}: {written}");
                refused += 1;
            }
        }
    }
    // The two axioms with a W3C form, a key with one property and two with
    // spaces read the same.
    assert_eq!((refused, same), (52, 5));
}

#[tokio::test]
async fn the_writer_knows_what_the_owl_api_opens() {
    for text in Text::all() {
        if matches!(text.kind, Kind::Other | Kind::Declared) {
            continue;
        }
        let events = read(&text.document(), true).await.unwrap();
        let writer = writer(text.kind);
        let opens = axioms(&events).all(|axiom| writer.opens_in_owl_api(axiom));
        assert_eq!(opens, text.opens, "{}", text.frames);
    }
    // A number in quotes is several words.
    let events = read(
        &format!("{TOP}\nClass: Annotations: ex:n 5 ex:New\n{FRAMES}"),
        true,
    )
    .await
    .unwrap();
    let limits = RenderLimits {
        output_bytes: size(1 << 12),
        iri_bytes: size(256),
        depth: 32,
    };
    let quoted = ManchesterWriter::new(Vec::new(), limits)
        .unwrap()
        .with_owl_api_forms();
    assert!(!axioms(&events).all(|axiom| quoted.opens_in_owl_api(axiom)));
}

/// Only the last frame counts, so nothing else has to be kept.
#[tokio::test]
async fn a_frame_continues_only_directly_after_itself() {
    let some_a = || some("p", class("A"));
    let sub = |class_, of| Axiom::sub_class_of(class_, class(of));
    let both = |a, b| ClassExpression::object_intersection_of(vec![class(a), class(b)]).unwrap();
    let pair = Axiom::disjoint_classes(vec![some_a(), class("C")]).unwrap();
    let events = document(vec![
        sub(some_a(), "B"),
        sub(some_a(), "C"),
        sub(some("p", class("B")), "C"),
        sub(some_a(), "D"),
        pair,
        sub(some_a(), "E"),
        sub(both("A", "B"), "C"),
        // The same set, but not the same text.
        sub(both("B", "A"), "D"),
        sub(class("A"), "B"),
    ]);
    let writer = plain_writer().with_owl_api_forms();
    assert_eq!(
        write(writer, &events).await,
        "Prefix: ex: <http://example.org/>
Ontology:

Class: ex:p some ex:A
    SubClassOf: ex:B
    SubClassOf: ex:C

Class: ex:p some ex:B
    SubClassOf: ex:C

Class: ex:p some ex:A
    SubClassOf: ex:D

DisjointClasses: ex:p some ex:A, ex:C

Class: ex:p some ex:A
    SubClassOf: ex:E

Class: ex:A and ex:B
    SubClassOf: ex:C

Class: ex:B and ex:A
    SubClassOf: ex:D

Class: ex:A
    SubClassOf: ex:B
"
    );
}

#[tokio::test]
async fn each_option_is_for_its_own_forms() {
    for text in Text::all() {
        let events = read(&text.document(), true).await.unwrap();
        let has_form = |axiom: &Axiom| match axiom {
            Axiom::Declaration { annotations, .. } => !annotations.is_empty(),
            Axiom::SubClassOf { sub_class, .. } => !matches!(sub_class, ClassExpression::Named(_)),
            Axiom::HasKey { class, .. } => !matches!(class, ClassExpression::Named(_)),
            _ => false,
        };
        let mut writer = plain_writer().with_commas_in_keys();
        for event in &events {
            let result = writer.write_event(event).await;
            let is_form = matches!(event, DocumentEvent::Axiom(axiom) if has_form(axiom));
            assert_eq!(
                matches!(result, Err(WriteError::Unsupported { .. })),
                is_form,
                "{}",
                text.frames
            );
        }
    }
    // Commas are not written without their option.
    let spaces = Text::all().into_iter().filter(|it| it.kind == Kind::Spaces);
    for text in spaces {
        let events = read(&text.document(), true).await.unwrap();
        assert_eq!(write(plain_writer(), &events).await, text.document());
    }
}

/// These have no text that the OWL API reads.
#[tokio::test]
async fn axioms_about_an_inverse_property_stay_an_error() {
    let inverse = || ObjectPropertyExpression::inverse_of(iri("http://example.org/p"));
    let domain = Axiom::object_property_domain(inverse(), class("A"));
    for axiom in [domain, Axiom::functional_object_property(inverse())] {
        let events = document(vec![axiom]);
        let mut writers = [plain_writer(), writer(Kind::Written)];
        let mut errors = Vec::new();
        for writer in &mut writers {
            for event in &events[..2] {
                writer.write_event(event).await.unwrap();
            }
            let error = writer.write_event(&events[2]).await.unwrap_err();
            assert!(matches!(error, WriteError::Unsupported { .. }));
            errors.push(error.to_string());
        }
        assert_eq!(errors[0], errors[1]);
    }
}

/// A form that is too long for the limit writes nothing, and the next axiom
/// continues the frame that was open before.
#[tokio::test]
async fn a_refused_form_leaves_nothing() {
    let long = |length: usize| {
        let of = iri(&format!("http://example.org/{}", "x".repeat(length)));
        Axiom::sub_class_of(some("p", ClassExpression::named(of)), class("B"))
    };
    let limits = RenderLimits {
        output_bytes: size(60),
        iri_bytes: size(256),
        depth: 32,
    };
    let mut writer = ManchesterWriter::new(Vec::new(), limits)
        .unwrap()
        .with_owl_api_forms();
    let entity = Entity::class(iri("http://example.org/A"));
    let events = document(vec![long(3), long(90), long(3), Axiom::declaration(entity)]);
    for (index, event) in events.iter().enumerate() {
        let result = writer.write_event(event).await;
        assert_eq!(result.is_err(), index == 3, "{index}: {result:?}");
    }
    let text = String::from_utf8(writer.finish().unwrap()).unwrap();
    assert_eq!(text.matches("Class: ex:p some ex:xxx").count(), 1, "{text}");
    assert_eq!(text.matches("SubClassOf: ex:B").count(), 2, "{text}");
}
