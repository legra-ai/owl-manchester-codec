use iri_rfc3987::Iri;
use owl_structural_model::{Axiom, Comment, EventComments, OntologyId};

use super::{
    WriteError, WriterForms,
    comments::{Lines, Space},
    placement::Placement,
    prefixes::WriterPrefixes,
    subject::FrameSubject,
};
use crate::{
    DocumentEvent, Limits, RenderLimits,
    prefixes::StandardPrefix,
    render::{Group, Layout, Renderer},
};

/// Document position, mirroring the reader's stages.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Prefixes,
    Imports,
    OntologyAnnotations,
    Body,
    Done,
}

impl Stage {
    fn expected(self) -> &'static str {
        match self {
            Self::Prefixes => "Prefix or Ontology",
            Self::Imports => "Import, OntologyAnnotation, Axiom or End",
            Self::OntologyAnnotations => "OntologyAnnotation, Axiom or End",
            Self::Body => "Axiom or End",
            Self::Done => "no further event",
        }
    }
}

struct OpenFrame {
    subject: FrameSubject,
    datatype_defined: bool,
    /// The OWL API refuses `Annotations:` from here on.
    is_past_annotations: bool,
}

/// Renders one event at a time into a bounded text chunk.
///
/// Only the open frame subject is retained between events. A failed
/// rendering leaves the state unchanged and returns no text.
pub(super) struct EventWriter {
    limits: RenderLimits,
    annotation_depth: usize,
    blank_scope: Option<Iri<String>>,
    prefixes: WriterPrefixes,
    stage: Stage,
    open: Option<OpenFrame>,
    /// What was written last.
    space: Space,
    /// Opens clauses that are too long, if asked for.
    layout: Option<Layout>,
    /// Whether numbers go without quotes where that is safe.
    short_numbers: bool,
    /// The same for facets, where the OWL API gives the number the restricted
    /// datatype.
    facet_numbers: bool,
    forms: WriterForms,
}

impl EventWriter {
    pub(super) fn new(limits: RenderLimits) -> Result<Self, WriteError> {
        Renderer::new(limits, None)?;
        Ok(Self {
            limits,
            annotation_depth: Limits::ANNOTATION_DEPTH,
            blank_scope: None,
            prefixes: WriterPrefixes::new(),
            stage: Stage::Prefixes,
            open: None,
            space: Space::Empty,
            layout: None,
            short_numbers: false,
            facet_numbers: false,
            forms: WriterForms::default(),
        })
    }

    pub(super) fn set_blank_scope(&mut self, scope: Iri<String>) {
        self.blank_scope = Some(scope);
    }

    pub(super) const fn set_annotation_depth(&mut self, depth: usize) {
        self.annotation_depth = depth;
    }

    pub(super) fn set_line_width(&mut self, characters: usize) {
        self.layout = Some(Layout::new(characters));
    }

    pub(super) const fn set_short_numbers(&mut self) {
        self.short_numbers = true;
    }

    pub(super) const fn set_facet_numbers(&mut self) {
        self.facet_numbers = true;
    }

    pub(super) const fn forms(&mut self) -> &mut WriterForms {
        &mut self.forms
    }

    /// Whether the OWL API opens what is written for `axiom`.
    pub(super) fn opens_in_owl_api(&self, axiom: &Axiom) -> bool {
        self.forms.open_in_owl_api(axiom, self.short_numbers, || {
            Renderer::new(self.limits, self.blank_scope.as_ref())
        })
    }

    pub(super) fn is_done(&self) -> bool {
        self.stage == Stage::Done
    }

    /// Render comments that belong to no event.
    pub(super) fn comments(&mut self, comments: &[Comment]) -> Result<String, WriteError> {
        let mut lines = Lines::new(self.limits);
        lines.comments(comments, "")?;
        let text = lines.into_text();
        if !text.is_empty() {
            self.space = match Space::after(&text) {
                Space::Any => Space::Missing,
                space => space,
            };
        }
        Ok(text)
    }

    /// Whether an empty line, or nothing, was written last.
    pub(super) fn is_spaced(&self) -> bool {
        self.space == Space::Empty
    }

    /// An empty line was written.
    pub(super) const fn spaced(&mut self) {
        self.space = Space::Empty;
    }

    pub(super) fn render(
        &mut self,
        event: &DocumentEvent,
        comments: EventComments<'_>,
    ) -> Result<String, WriteError> {
        if let (DocumentEvent::Prefix { name, namespace }, Stage::Prefixes) = (event, self.stage) {
            return self.prefix(name, namespace, comments);
        }
        let mut renderer = Renderer::new(self.limits, self.blank_scope.as_ref())?
            .with_annotation_depth(self.annotation_depth)
            .with_prefixes(&mut self.prefixes)
            .with_short_numbers(self.short_numbers)
            .with_facet_numbers(self.facet_numbers)
            .with_layout(self.layout.as_mut());
        let (stage, open) = match (event, self.stage) {
            (DocumentEvent::Ontology(identity), Stage::Prefixes) => {
                ontology(&mut renderer, identity)?;
                (Stage::Imports, None)
            }
            (DocumentEvent::Import(iri), Stage::Imports) => {
                renderer.push("Import: ")?;
                renderer.full_iri(iri)?;
                renderer.push("\n")?;
                (Stage::Imports, None)
            }
            (
                DocumentEvent::OntologyAnnotation(annotation),
                Stage::Imports | Stage::OntologyAnnotations,
            ) => {
                renderer.push("Annotations: ")?;
                renderer.start(Group::Body);
                renderer.annotation(annotation)?;
                renderer.end();
                renderer.push("\n")?;
                (Stage::OntologyAnnotations, None)
            }
            (
                DocumentEvent::Axiom(axiom),
                Stage::Imports | Stage::OntologyAnnotations | Stage::Body,
            ) => {
                let open = self.open.as_ref();
                let subject = open.map(|frame| &frame.subject);
                let placement = Placement::of(axiom, subject, self.forms).map_err(|refusal| {
                    refusal.into_error(axiom, self.limits, self.blank_scope.as_ref())
                })?;
                let open = Self::axiom(open, &mut renderer, axiom, placement)?;
                (Stage::Body, open)
            }
            (DocumentEvent::End, Stage::Imports | Stage::OntologyAnnotations | Stage::Body) => {
                (Stage::Done, None)
            }
            (event, stage) => {
                return Err(WriteError::OutOfOrder {
                    event: event_name(event),
                    expected: stage.expected(),
                });
            }
        };
        let before = match (event, self.space) {
            (DocumentEvent::Ontology(_), space) => space,
            (_, Space::Missing) => Space::Any,
            (_, space) => space,
        };
        let text = Lines::new(self.limits).event(renderer.into_output()?, comments, before)?;
        // Nothing is written for the end.
        if !text.is_empty() {
            self.space = Space::after(&text);
        }
        self.stage = stage;
        self.open = open;
        Ok(text)
    }

    /// Render a prefix declaration with its full namespace IRI and record
    /// it for the prefixed names of later events.
    fn prefix(
        &mut self,
        name: &str,
        namespace: &Iri<String>,
        comments: EventComments<'_>,
    ) -> Result<String, WriteError> {
        let rejected = || WriteError::PrefixDeclaration {
            name: name.to_owned(),
        };
        if let Some(standard) = StandardPrefix::of(name)
            && standard.namespace() != namespace.as_str()
        {
            return Err(WriteError::StandardPrefix {
                name: name.to_owned(),
                namespace: Box::new(namespace.clone()),
                standard: standard.namespace(),
            });
        }
        self.prefixes
            .check(name, namespace)
            .map_err(|_| rejected())?;
        let mut renderer = Renderer::new(self.limits, None)?;
        renderer.push("Prefix: ")?;
        renderer.push(name)?;
        renderer.push(": ")?;
        renderer.full_iri(namespace)?;
        renderer.push("\n")?;
        let text = Lines::new(self.limits).event(renderer.into_output()?, comments, Space::Any)?;
        self.prefixes
            .declare(name, namespace.clone())
            .map_err(|_| rejected())?;
        self.space = Space::after(&text);
        Ok(text)
    }

    /// Render one axiom and return the frame left open after it.
    fn axiom(
        open: Option<&OpenFrame>,
        renderer: &mut Renderer<'_>,
        axiom: &Axiom,
        placement: Placement<'_>,
    ) -> Result<Option<OpenFrame>, WriteError> {
        let (subject, clause) = match placement {
            Placement::Declaration {
                entity,
                annotations,
            } => {
                let subject = FrameSubject::Named(entity.clone());
                if annotations.is_empty() {
                    subject.render_header(renderer)?;
                } else {
                    FrameSubject::render_declaration(entity, annotations, renderer)?;
                }
                return Ok(Some(OpenFrame {
                    subject,
                    datatype_defined: false,
                    is_past_annotations: false,
                }));
            }
            Placement::Miscellaneous(miscellaneous) => {
                miscellaneous.render(renderer, axiom.annotations())?;
                return Ok(None);
            }
            Placement::Clause { subject, clause } => (subject, clause),
            Placement::ExpressionClause { class, clause } => {
                (FrameSubject::expression(class, renderer)?, clause)
            }
        };
        let definition = clause.is_datatype_definition();
        // Continue the open frame unless a datatype already has its
        // single definition there, or an annotation comes too late for
        // the OWL API. A new header implies a declaration.
        let continued = open.filter(|frame| {
            frame.subject == subject
                && !(definition && frame.datatype_defined)
                && !(clause.is_annotation() && frame.is_past_annotations)
        });
        if continued.is_none() {
            subject.render_header(renderer)?;
        }
        clause.render(renderer, axiom.annotations())?;
        Ok(Some(OpenFrame {
            subject,
            datatype_defined: definition || continued.is_some_and(|frame| frame.datatype_defined),
            is_past_annotations: clause.ends_annotations()
                || continued.is_some_and(|frame| frame.is_past_annotations),
        }))
    }
}

/// The addresses of the ontology, its version and its imports are written in
/// full, as the OWL API does, so that a file does not change between tools.
fn ontology(renderer: &mut Renderer<'_>, identity: &OntologyId) -> Result<(), WriteError> {
    renderer.push("Ontology:")?;
    for iri in [identity.ontology_iri(), identity.version_iri()]
        .into_iter()
        .flatten()
    {
        renderer.push(" ")?;
        renderer.full_iri(iri)?;
    }
    renderer.push("\n")?;
    Ok(())
}

fn event_name(event: &DocumentEvent) -> &'static str {
    match event {
        DocumentEvent::Prefix { .. } => "Prefix",
        DocumentEvent::Ontology(_) => "Ontology",
        DocumentEvent::Import(_) => "Import",
        DocumentEvent::OntologyAnnotation(_) => "OntologyAnnotation",
        DocumentEvent::Axiom(_) => "Axiom",
        DocumentEvent::End => "End",
    }
}
