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

use crate::{corpus::Corpus, tree_sitter::TreeSitter};

type HornedOntology = ComponentMappedOntology<RcStr, RcAnnotatedComponent>;

/// One measured operation.
#[derive(Clone, Copy)]
pub enum Subject {
    ManchesterCodecRead,
    ManchesterCodecReadCollect,
    HornedOwlRead,
    HornedPestRead,
    TreeSitterRead,
    ManchesterCodecWrite,
    HornedOwlWrite,
}

/// A group of subjects that do the same work on the same corpus.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Read,
    Write,
}

impl Operation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
        }
    }
}

/// Which side of the comparison a subject is on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Ours,
    Competitor,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ours => "ours",
            Self::Competitor => "competitor",
        }
    }
}

/// The parsed input a writer starts from, prepared outside the measurement.
pub enum Input {
    Text,
    Events(Vec<DocumentEvent>),
    Ontology(Box<HornedOntology>),
}

impl Subject {
    pub const ALL: [Self; 7] = [
        Self::ManchesterCodecRead,
        Self::ManchesterCodecReadCollect,
        Self::HornedOwlRead,
        Self::HornedPestRead,
        Self::TreeSitterRead,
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
            Self::TreeSitterRead => "read  tree-sitter-owl-ms 1.5",
            Self::ManchesterCodecWrite => "write owl-manchester-codec",
            Self::HornedOwlWrite => "write horned-owl 7.1",
        }
    }

    /// The stable name of the subject in the `BENCH_RESULTS` table.
    pub fn name(self) -> &'static str {
        match self {
            Self::ManchesterCodecRead => "owl-manchester-codec",
            Self::ManchesterCodecReadCollect => "owl-manchester-codec+Vec",
            Self::HornedOwlRead => "horned-owl",
            Self::HornedPestRead => "horned-pest",
            Self::TreeSitterRead => "tree-sitter-owl-ms",
            Self::ManchesterCodecWrite => "owl-manchester-codec",
            Self::HornedOwlWrite => "horned-owl",
        }
    }

    /// The operation whose subjects share a corpus and are compared.
    pub fn operation(self) -> Operation {
        match self {
            Self::ManchesterCodecWrite | Self::HornedOwlWrite => Operation::Write,
            _ => Operation::Read,
        }
    }

    /// Whether the subject is this crate or a competitor.
    pub fn side(self) -> Side {
        match self {
            Self::ManchesterCodecRead
            | Self::ManchesterCodecReadCollect
            | Self::ManchesterCodecWrite => Side::Ours,
            _ => Side::Competitor,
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
            (Self::TreeSitterRead, _) => TreeSitter::frames(corpus.text()),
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

pub(crate) struct Codec {
    runtime: Runtime,
}

impl Codec {
    pub(crate) fn new() -> Self {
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

    pub(crate) fn count(&self, corpus: &Corpus) -> usize {
        self.runtime.block_on(async {
            let mut reader = Self::reader(corpus.text());
            let mut axioms = 0;
            while let Some(event) = reader.next_event().await.expect("corpus reads") {
                axioms += usize::from(matches!(event, DocumentEvent::Axiom(_)));
            }
            axioms
        })
    }

    pub(crate) fn events(&self, corpus: &Corpus) -> Vec<DocumentEvent> {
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
        self.render(events).len()
    }

    pub(crate) fn render(&self, events: &[DocumentEvent]) -> Vec<u8> {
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
            writer.finish().expect("complete document")
        })
    }
}

pub(crate) struct Horned;

impl Horned {
    pub(crate) fn read(corpus: &Corpus) -> HornedOntology {
        omn::read(Cursor::new(corpus.text()), ParserConfiguration::default())
            .expect("horned-owl reads the corpus")
            .0
    }

    pub(crate) fn read_pest(corpus: &Corpus) -> HornedOntology {
        horned_pest::omn::read(Cursor::new(corpus.text()), ParserConfiguration::default())
            .expect("horned-pest reads the corpus")
            .0
    }

    fn write(ontology: &HornedOntology) -> usize {
        Self::render(ontology).len()
    }

    pub(crate) fn render(ontology: &HornedOntology) -> Vec<u8> {
        omn::write(Vec::new(), ontology, None).expect("horned-owl writes the corpus")
    }
}
