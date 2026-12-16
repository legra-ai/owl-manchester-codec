use iri_rfc3987::Iri;
use owl_structural_model::{Axiom, OntologyId};
use rdf_winnow::pn::is_pn_chars_base;

use super::{WriteError, placement::Placement, subject::FrameSubject};
use crate::{
    DocumentEvent, RenderLimits, frame_keyword, render::Renderer, reserved, standard_prefix,
    valid_name,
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
}

/// Renders one event at a time into a bounded text chunk.
///
/// Only the open frame subject is retained between events. A failed
/// rendering leaves the state unchanged and returns no text.
pub(super) struct EventWriter {
    limits: RenderLimits,
    blank_scope: Option<Iri<String>>,
    stage: Stage,
    open: Option<OpenFrame>,
}

impl EventWriter {
    pub(super) fn new(limits: RenderLimits) -> Result<Self, WriteError> {
        Renderer::new(limits, None)?;
        Ok(Self {
            limits,
            blank_scope: None,
            stage: Stage::Prefixes,
            open: None,
        })
    }

    pub(super) fn set_blank_scope(&mut self, scope: Iri<String>) {
        self.blank_scope = Some(scope);
    }

    pub(super) fn is_done(&self) -> bool {
        self.stage == Stage::Done
    }

    pub(super) fn render(&mut self, event: &DocumentEvent) -> Result<String, WriteError> {
        let mut renderer = Renderer::new(self.limits, self.blank_scope.as_ref())?;
        let (stage, open) = match (event, self.stage) {
            (DocumentEvent::Prefix { name, namespace }, Stage::Prefixes) => {
                prefix(&mut renderer, name, namespace)?;
                (Stage::Prefixes, None)
            }
            (DocumentEvent::Ontology(identity), Stage::Prefixes) => {
                ontology(&mut renderer, identity)?;
                (Stage::Imports, None)
            }
            (DocumentEvent::Import(iri), Stage::Imports) => {
                renderer.push("Import: ")?;
                renderer.iri(iri)?;
                renderer.push("\n")?;
                (Stage::Imports, None)
            }
            (
                DocumentEvent::OntologyAnnotation(annotation),
                Stage::Imports | Stage::OntologyAnnotations,
            ) => {
                renderer.push("Annotations: ")?;
                renderer.annotation(annotation)?;
                renderer.push("\n")?;
                (Stage::OntologyAnnotations, None)
            }
            (
                DocumentEvent::Axiom(axiom),
                Stage::Imports | Stage::OntologyAnnotations | Stage::Body,
            ) => (Stage::Body, self.axiom(&mut renderer, axiom)?),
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
        self.stage = stage;
        self.open = open;
        Ok(renderer.into_output())
    }

    /// Render one axiom and return the frame left open after it.
    fn axiom(
        &self,
        renderer: &mut Renderer<'_>,
        axiom: &Axiom,
    ) -> Result<Option<OpenFrame>, WriteError> {
        let open = self.open.as_ref();
        match Placement::of(axiom, open.map(|frame| &frame.subject))? {
            Placement::Declaration(entity) => {
                let subject = FrameSubject::Named(entity.clone());
                subject.render_header(renderer)?;
                Ok(Some(OpenFrame {
                    subject,
                    datatype_defined: false,
                }))
            }
            Placement::Clause { subject, clause } => {
                let definition = clause.is_datatype_definition();
                // Continue the open frame unless a datatype already has its
                // single definition there. A new header implies a declaration.
                let continued = open.filter(|frame| {
                    frame.subject == subject && !(definition && frame.datatype_defined)
                });
                if continued.is_none() {
                    subject.render_header(renderer)?;
                }
                clause.render(renderer, axiom.annotations())?;
                Ok(Some(OpenFrame {
                    subject,
                    datatype_defined: definition
                        || continued.is_some_and(|frame| frame.datatype_defined),
                }))
            }
            Placement::Miscellaneous(miscellaneous) => {
                miscellaneous.render(renderer, axiom.annotations())?;
                Ok(None)
            }
        }
    }
}

fn prefix(
    renderer: &mut Renderer<'_>,
    name: &str,
    namespace: &Iri<String>,
) -> Result<(), WriteError> {
    let valid = name.is_empty()
        || (!reserved(name) && !frame_keyword(name) && valid_name(name, is_pn_chars_base));
    if !valid || standard_prefix(name).is_some_and(|fixed| fixed != namespace.as_str()) {
        return Err(WriteError::PrefixDeclaration {
            name: name.to_owned(),
        });
    }
    renderer.push("Prefix: ")?;
    renderer.push(name)?;
    renderer.push(": ")?;
    renderer.iri(namespace)?;
    renderer.push("\n")?;
    Ok(())
}

fn ontology(renderer: &mut Renderer<'_>, identity: &OntologyId) -> Result<(), WriteError> {
    renderer.push("Ontology:")?;
    for iri in [identity.ontology_iri(), identity.version_iri()]
        .into_iter()
        .flatten()
    {
        renderer.push(" ")?;
        renderer.iri(iri)?;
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
