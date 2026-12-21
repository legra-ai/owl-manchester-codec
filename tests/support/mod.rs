//! Shared reader and writer harness for document round trips.
// Each integration test crate uses a different subset of this harness.
#![allow(dead_code)]

use std::{
    collections::HashMap,
    num::NonZeroUsize,
    pin::Pin,
    task::{Context, Poll},
};

use iri_rfc3987::Iri;
use owl_manchester_codec::{
    DocumentEvent, DocumentLimits, Limits, ManchesterReader, ManchesterWriter, NameRole,
    ReaderBuffers, RenderLimits,
};
use owl_structural_model::Axiom;
use tokio::io::{AsyncRead, ReadBuf};

pub const SCOPE: &str = "urn:document-scope";

pub fn iri(text: &str) -> Iri<String> {
    Iri::parse_owned(text.to_owned()).unwrap()
}

fn size(value: usize) -> NonZeroUsize {
    NonZeroUsize::new(value).unwrap()
}

pub fn render_limits() -> RenderLimits {
    RenderLimits {
        output_bytes: size(1 << 16),
        iri_bytes: size(4096),
        depth: 32,
    }
}

pub fn document_limits() -> DocumentLimits {
    DocumentLimits {
        token_bytes: size(4096),
        prefixes: 8,
    }
}

/// Every event of `reader`, how reading ended, and the reader's buffers.
pub async fn drain<R: AsyncRead + Unpin>(
    mut reader: ManchesterReader<R>,
) -> (Vec<DocumentEvent>, String, ReaderBuffers) {
    let mut events = Vec::new();
    loop {
        match reader.next_event().await {
            Ok(Some(event)) => events.push(event),
            end => return (events, format!("{end:?}"), reader.into_buffers()),
        }
    }
}

/// The data properties of one fixture, matched by local name. Every other
/// property operand resolves to an object property.
#[derive(Clone, Copy)]
pub struct DataProperties(pub &'static [&'static str]);

impl DataProperties {
    fn confirms(self, iri: &Iri<String>, role: NameRole) -> bool {
        let local = iri
            .as_str()
            .rsplit(['#', '/', ':'])
            .next()
            .unwrap_or_default();
        let data = self.0.contains(&local);
        match role {
            NameRole::DataProperty => data,
            NameRole::ObjectProperty => !data,
            _ => false,
        }
    }

    /// `reader` with class expressions, these properties and [`SCOPE`].
    pub fn configure<R: AsyncRead + Unpin>(
        self,
        reader: ManchesterReader<R>,
    ) -> ManchesterReader<R> {
        reader.with_class_expressions(
            Limits {
                input_bytes: size(4096),
                iri_bytes: size(4096),
                depth: 32,
            },
            Some(iri(SCOPE)),
            move |iri, role| self.confirms(iri, role),
        )
    }

    pub async fn read(self, text: &str) -> Vec<DocumentEvent> {
        self.read_from(text.as_bytes()).await
    }

    /// Read every event from `source`.
    pub async fn read_from(self, source: impl AsyncRead + Unpin) -> Vec<DocumentEvent> {
        let mut reader = self.configure(ManchesterReader::new(source, document_limits()));
        let mut events = Vec::new();
        while let Some(event) = reader.next_event().await.unwrap() {
            events.push(event);
        }
        assert_eq!(events.last(), Some(&DocumentEvent::End));
        events
    }

    /// Read `text`, write it, read the output again, and check that the
    /// header events and the axiom multiset survive. Return the first events
    /// and the written document.
    pub async fn round_trip(self, text: &str) -> (Vec<DocumentEvent>, String) {
        let events = self.read(text).await;
        let written = write(&events).await;
        let reread = self.read(&written).await;
        assert_eq!(Document::new(&reread), Document::new(&events), "{written}");
        // The written form is a fixed point of a second round trip.
        assert_eq!(write(&reread).await, written);
        (events, written)
    }
}

pub fn writer() -> ManchesterWriter<Vec<u8>> {
    ManchesterWriter::new(Vec::new(), render_limits())
        .unwrap()
        .with_blank_scope(iri(SCOPE))
}

pub async fn write(events: &[DocumentEvent]) -> String {
    let mut writer = writer();
    for event in events {
        writer.write_event(event).await.unwrap();
    }
    String::from_utf8(writer.finish().unwrap()).unwrap()
}

/// Ordered header events plus the multiset of axioms.
#[derive(Debug, PartialEq, Eq)]
pub struct Document {
    header: Vec<DocumentEvent>,
    axioms: HashMap<Axiom, usize>,
}

impl Document {
    pub fn new(events: &[DocumentEvent]) -> Self {
        let mut header = Vec::new();
        let mut axioms = HashMap::new();
        for event in events {
            match event {
                DocumentEvent::Axiom(axiom) => {
                    *axioms.entry(axiom.as_ref().clone()).or_default() += 1
                }
                other => header.push(other.clone()),
            }
        }
        Self { header, axioms }
    }
}

/// The functional-syntax names of the axiom kinds in `events`.
pub fn kinds(events: &[DocumentEvent]) -> std::collections::BTreeSet<&'static str> {
    events
        .iter()
        .filter_map(|event| match event {
            DocumentEvent::Axiom(axiom) => Some(axiom.kind().functional_syntax_production()),
            _ => None,
        })
        .collect()
}

/// A source that yields one byte per read, so every token longer than one
/// byte crosses a read boundary.
pub struct OneByteAtATime<'a>(pub &'a [u8]);

impl AsyncRead for OneByteAtATime<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if let Some((&first, rest)) = self.0.split_first() {
            buffer.put_slice(&[first]);
            self.0 = rest;
        }
        Poll::Ready(Ok(()))
    }
}
