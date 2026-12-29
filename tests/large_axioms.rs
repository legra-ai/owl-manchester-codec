//! The default limits take the axioms of large ontologies, and nesting can go
//! as deep as it is told.

mod support;

use std::num::NonZeroUsize;

use owl_manchester_codec::{
    DocumentEvent, Limits, ManchesterReader, ManchesterWriter, Name, NameRole, ReadError,
    ReadFailure, RenderError, RenderLimits, WriteError, parse_class_expression, parse_data_range,
    render_class_expression, render_data_range,
};
use support::document_limits;

fn size(value: usize) -> NonZeroUsize {
    NonZeroUsize::new(value).unwrap()
}

fn limits(depth: usize) -> Limits {
    Limits {
        input_bytes: size(1 << 20),
        iri_bytes: size(256),
        depth,
    }
}

fn render_limits(depth: usize) -> RenderLimits {
    RenderLimits {
        output_bytes: size(1 << 24),
        iri_bytes: size(256),
        depth,
    }
}

async fn read<R: tokio::io::AsyncRead + Unpin>(
    mut reader: ManchesterReader<R>,
) -> Result<Vec<DocumentEvent>, ReadFailure> {
    let mut events = Vec::new();
    while let Some(event) = reader.next_event().await? {
        events.push(event);
    }
    Ok(events)
}

#[tokio::test]
async fn long_lists_are_read() {
    let members: Vec<_> = (0..100_000)
        .map(|index| format!("<urn:i:{index}>"))
        .collect();
    let axiom = format!("DifferentIndividuals: {}\n", members.join(", "));
    let document = format!("Ontology:\n{axiom}");
    let reader = ManchesterReader::new(document.as_bytes(), document_limits());
    let events = read(reader).await.unwrap();
    let mut writer = ManchesterWriter::new(Vec::new(), render_limits(32)).unwrap();
    for event in &events {
        writer.write_event(event).await.unwrap();
    }
    // The text is compared: two lists would take quadratic time.
    let text = String::from_utf8(writer.finish().unwrap()).unwrap();
    assert!(text.contains(axiom.trim_end()));
}

#[test]
fn expressions_nest_as_deep_as_they_are_told() {
    let depth = Limits::MAX_DEPTH;
    for (open, close, levels) in [("not (", ")", 2), ("(", ")", 1), ("<urn:p> some (", ")", 2)] {
        let nested = |count: usize| {
            let count = count / levels;
            format!("{}<urn:C>{}", open.repeat(count), close.repeat(count))
        };
        let parse = |text: &str| {
            parse_class_expression(text, limits(depth), |name, role| match name {
                Name::Full(name) if role != NameRole::DataProperty => Some(name.into()),
                _ => None,
            })
        };
        let text = nested(depth);
        let expression = parse(&text).unwrap();
        let rendered = render_class_expression(&expression, render_limits(depth), None).unwrap();
        assert_eq!(parse(&rendered).unwrap(), expression);
        assert!(parse(&nested(depth + 2)).is_err());
    }
    let datatype = |name: Name<'_>, _| match name {
        Name::Full(name) => Some(name.into()),
        Name::Short(_) => None,
    };
    let count = depth / 2;
    let text = format!("{}<urn:D>{}", "not (".repeat(count), ")".repeat(count));
    let range = parse_data_range(&text, limits(depth), datatype).unwrap();
    render_data_range(&range, render_limits(depth)).unwrap();
}

#[tokio::test]
async fn documents_nest_as_deep_as_they_are_told() {
    let depth = Limits::MAX_DEPTH;
    let class = format!("{}<urn:C>{}", "not (".repeat(128), ")".repeat(128));
    let document = format!("Ontology:\nClass: <urn:C>\n    SubClassOf: {class}\n");
    let read = |depth| {
        let reader = ManchesterReader::new(document.as_bytes(), document_limits());
        read(reader.with_class_expressions(limits(depth), None, |_, _| true))
    };
    assert!(read(depth - 1).await.is_err());
    let events = read(depth).await.unwrap();
    let mut writer = ManchesterWriter::new(Vec::new(), render_limits(depth)).unwrap();
    for event in &events {
        writer.write_event(event).await.unwrap();
    }
    let text = String::from_utf8(writer.finish().unwrap()).unwrap();
    // The writer groups only where the grammar needs it.
    assert_eq!(text.matches("not ").count(), 128);
}

#[tokio::test]
async fn annotations_nest_as_deep_as_they_are_told() {
    let document = |depth| {
        format!(
            "Ontology: {}{}",
            "Annotations: ".repeat(depth),
            "<urn:p> <urn:v> ".repeat(depth)
        )
    };
    for (limit, deepest) in [(None, 64), (Some(100), 100), (Some(usize::MAX), 256)] {
        let read = |text: String| async move {
            let mut reader = ManchesterReader::new(text.as_bytes(), document_limits());
            if let Some(limit) = limit {
                reader = reader.with_annotation_depth_limit(size(limit));
            }
            read(reader).await
        };
        let events = read(document(deepest)).await.unwrap();
        let error = read(document(deepest + 1)).await.unwrap_err();
        assert!(
            matches!(error.error, ReadError::AnnotationDepthLimit { limit, .. } if limit == deepest)
        );

        for (depth, fits) in [(deepest, true), (deepest - 1, false)] {
            let mut writer = ManchesterWriter::new(Vec::new(), render_limits(32))
                .unwrap()
                .with_annotation_depth_limit(size(depth));
            writer.write_event(&events[0]).await.unwrap();
            let written = writer.write_event(&events[1]).await;
            assert_eq!(written.is_ok(), fits);
            if let Err(error) = written {
                assert!(
                    matches!(error, WriteError::Render(RenderError::DepthLimit { limit })
                    if limit == depth)
                );
            }
        }
    }
}
