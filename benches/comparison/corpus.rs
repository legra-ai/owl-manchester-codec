use std::fmt::Write;

/// A generated ontology that every compared reader accepts.
pub struct Corpus {
    classes: usize,
    text: String,
}

impl Corpus {
    const DEFAULT_CLASSES: usize = 20_000;
    /// The size used when `cargo test --all-targets` runs the benchmark
    /// without `--bench`, as a smoke test.
    const SMOKE_CLASSES: usize = 50;
    const OBJECT_PROPERTIES: usize = 32;
    const DATA_PROPERTIES: usize = 16;

    pub fn from_env() -> Self {
        let classes = std::env::var("BENCH_CLASSES")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(if std::env::args().any(|arg| arg == "--bench") {
                Self::DEFAULT_CLASSES
            } else {
                Self::SMOKE_CLASSES
            });
        Self::generate(classes)
    }

    pub fn generate(classes: usize) -> Self {
        let mut text = String::with_capacity(classes * 400);
        text.push_str(
            "Prefix: ex: <http://example.org/bench#>\n\
             Prefix: rdfs: <http://www.w3.org/2000/01/rdf-schema#>\n\
             Prefix: xsd: <http://www.w3.org/2001/XMLSchema#>\n\
             Ontology: <http://example.org/bench>\n\
             AnnotationProperty: rdfs:label\n\n",
        );
        for property in 0..Self::OBJECT_PROPERTIES {
            writeln!(text, "ObjectProperty: ex:p{property}\n    Domain: ex:C0\n").unwrap();
        }
        for property in 0..Self::DATA_PROPERTIES {
            writeln!(
                text,
                "DataProperty: ex:d{property}\n    Range: xsd:integer\n"
            )
            .unwrap();
        }
        for class in 0..classes {
            Self::class(&mut text, class, classes);
        }
        Self { classes, text }
    }

    fn class(text: &mut String, class: usize, classes: usize) {
        let parent = class / 2;
        let object = class % Self::OBJECT_PROPERTIES;
        let data = class % Self::DATA_PROPERTIES;
        let filler = (class * 7 + 3) % classes;
        let sibling = (class + 1) % classes;
        writeln!(
            text,
            "Class: ex:C{class}\n    Annotations: rdfs:label \"Class {class}\"@en\n    \
             SubClassOf: ex:C{parent}, ex:p{object} some ex:C{filler},\n        \
             ex:d{data} some xsd:integer, ex:p{object} only (ex:C{sibling} or ex:C{parent})\n    \
             DisjointWith: ex:C{sibling}\n\
             Individual: ex:i{class}\n    Types: ex:C{class}\n    \
             Facts: ex:p{object} ex:i{sibling}, ex:d{data} {class}\n"
        )
        .unwrap();
    }

    /// A corpus holding text that a subject wrote for `classes` classes.
    pub fn from_written(classes: usize, written: Vec<u8>) -> Self {
        let text = String::from_utf8(written).expect("Manchester output is UTF-8");
        Self { classes, text }
    }

    /// Frames in the generated text: one class and one individual per class,
    /// the object and data properties, and the label annotation property.
    pub fn frames(&self) -> usize {
        self.classes * 2 + Self::OBJECT_PROPERTIES + Self::DATA_PROPERTIES + 1
    }

    pub fn classes(&self) -> usize {
        self.classes
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Data properties are named `d<n>`; every other property is an object
    /// property.
    pub fn is_data_property(iri: &str) -> bool {
        iri.rsplit('#')
            .next()
            .is_some_and(|local| local.starts_with('d'))
    }
}
