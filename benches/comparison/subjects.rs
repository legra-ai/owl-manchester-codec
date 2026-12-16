use std::{io::Cursor, num::NonZeroUsize};

use horned_owl::{
    io::{ParserConfiguration, omn},
    model::{RcAnnotatedComponent, RcStr},
    ontology::component_mapped::ComponentMappedOntology,
};
use iri_rfc3987::Iri;
use owl_manchester_codec::{
    DocumentEvent, DocumentLimits, Limits, ManchesterReader, ManchesterWriter, NameRole,
    RenderLimits,
};
use tokio::runtime::Runtime;

use crate::corpus::Corpus;

type HornedOntology = ComponentMappedOntology<RcStr, RcAnnotatedComponent>;

/// One measured operation.
#[derive(Clone, Copy)]
pub enum Subject {
    ManchesterCodecRead,
    ManchesterCodecReadCollect,
    HornedOwlRead,
    HornedPestRead,
    ManchesterCodecWrite,
    HornedOwlWrite,
}

/// The parsed input a writer starts from, prepared outside the measurement.
pub enum Input {
    Text,
    Events(Vec<DocumentEvent>),
    Ontology(Box<HornedOntology>),
}

impl Subject {
    pub const ALL: [Self; 6] = [
        Self::ManchesterCodecRead,
        Self::ManchesterCodecReadCollect,
        Self::HornedOwlRead,
        Self::HornedPestRead,
        Self::ManchesterCodecWrite,
        Self::HornedOwlWrite,
    ];

    /// The subject chosen by its index in `ALL` through `BENCH_SUBJECT`.
    pub fn from_env() -> Option<Self> {
        let index: usize = std::env::var("BENCH_SUBJECT").ok()?.parse().ok()?;
        Self::ALL.get(index).copied()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ManchesterCodecRead => "read  owl-manchester-codec",
            Self::ManchesterCodecReadCollect => "read  owl-manchester-codec+Vec",
            Self::HornedOwlRead => "read  horned-owl 7.1 (nom)",
            Self::HornedPestRead => "read  horned-pest 0.2",
            Self::ManchesterCodecWrite => "write owl-manchester-codec",
            Self::HornedOwlWrite => "write horned-owl 7.1",
        }
    }

    pub fn prepare(self, corpus: &Corpus) -> Input {
        match self {
            Self::ManchesterCodecWrite => Input::Events(Codec::new().events(corpus)),
            Self::HornedOwlWrite => Input::Ontology(Box::new(Horned::read(corpus))),
            _ => Input::Text,
        }
    }

    /// Run once and return the number of axioms or output bytes.
    pub fn execute(self, input: &Input, corpus: &Corpus) -> usize {
        match (self, input) {
            (Self::ManchesterCodecRead, _) => Codec::new().count(corpus),
            (Self::ManchesterCodecReadCollect, _) => Codec::new().events(corpus).len(),
            (Self::HornedOwlRead, _) => Horned::read(corpus).i().into_iter().count(),
            (Self::HornedPestRead, _) => Horned::read_pest(corpus).i().into_iter().count(),
            (Self::ManchesterCodecWrite, Input::Events(events)) => Codec::new().write(events),
            (Self::HornedOwlWrite, Input::Ontology(ontology)) => Horned::write(ontology),
            _ => unreachable!("prepare supplies the matching input"),
        }
    }

    /// Run once without a prepared input.
    pub fn run(self, corpus: &Corpus) -> usize {
        self.execute(&self.prepare(corpus), corpus)
    }
}

struct Codec {
    runtime: Runtime,
}

impl Codec {
    fn new() -> Self {
        Self {
            runtime: tokio::runtime::Builder::new_current_thread()
                .build()
                .expect("current-thread runtime"),
        }
    }

    fn size(value: usize) -> NonZeroUsize {
        NonZeroUsize::new(value).expect("nonzero bound")
    }

    fn reader(text: &str) -> ManchesterReader<&[u8]> {
        ManchesterReader::new(
            text.as_bytes(),
            DocumentLimits {
                token_bytes: Self::size(4096),
                prefixes: 16,
            },
        )
        .with_class_expressions(
            Limits {
                input_bytes: Self::size(1 << 16),
                iri_bytes: Self::size(4096),
                depth: 32,
            },
            None,
            |iri: &Iri<String>, role| {
                let data = Corpus::is_data_property(iri.as_str());
                match role {
                    NameRole::DataProperty => data,
                    NameRole::ObjectProperty => !data,
                    _ => false,
                }
            },
        )
    }

    fn count(&self, corpus: &Corpus) -> usize {
        self.runtime.block_on(async {
            let mut reader = Self::reader(corpus.text());
            let mut axioms = 0;
            while let Some(event) = reader.next_event().await.expect("corpus reads") {
                axioms += usize::from(matches!(event, DocumentEvent::Axiom(_)));
            }
            axioms
        })
    }

    fn events(&self, corpus: &Corpus) -> Vec<DocumentEvent> {
        self.runtime.block_on(async {
            let mut reader = Self::reader(corpus.text());
            let mut events = Vec::new();
            while let Some(event) = reader.next_event().await.expect("corpus reads") {
                events.push(event);
            }
            events
        })
    }

    fn write(&self, events: &[DocumentEvent]) -> usize {
        self.runtime.block_on(async {
            let limits = RenderLimits {
                output_bytes: Self::size(1 << 16),
                iri_bytes: Self::size(4096),
                depth: 32,
            };
            let mut writer = ManchesterWriter::new(Vec::new(), limits).expect("valid limits");
            for event in events {
                writer.write_event(event).await.expect("corpus writes");
            }
            writer.finish().expect("complete document").len()
        })
    }
}

struct Horned;

impl Horned {
    fn read(corpus: &Corpus) -> HornedOntology {
        omn::read(Cursor::new(corpus.text()), ParserConfiguration::default())
            .expect("horned-owl reads the corpus")
            .0
    }

    fn read_pest(corpus: &Corpus) -> HornedOntology {
        horned_pest::omn::read(Cursor::new(corpus.text()), ParserConfiguration::default())
            .expect("horned-pest reads the corpus")
            .0
    }

    fn write(ontology: &HornedOntology) -> usize {
        omn::write(Vec::new(), ontology, None)
            .expect("horned-owl writes the corpus")
            .len()
    }
}
