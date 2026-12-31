//! [`WriterForms`]: which forms outside the W3C grammar are written, and which
//! of them the OWL API opens.

use owl_structural_model::{
    Annotation, AnnotationValue, Axiom, ClassExpression, OwlDatatype, OwlLiteral,
};
use rdf_structural_model::{LiteralFacets, RDF_PLAIN_LITERAL};

use crate::{
    RenderError,
    render::{Context, Renderer, is_bare_boolean},
    short_number::ShortNumber,
};

/// The forms outside the W3C grammar that the caller asked for.
#[derive(Clone, Copy, Default)]
pub(super) struct WriterForms {
    /// Frames about class expressions, and annotated declarations.
    pub(super) owl_api: bool,
    /// Commas between the properties of a key.
    pub(super) key_commas: bool,
}

impl WriterForms {
    pub(super) const fn key_separator(self) -> &'static str {
        if self.key_commas { ", " } else { " " }
    }

    /// `ManchesterWriter::opens_in_owl_api`. `renderer` gives an empty one.
    pub(super) fn open_in_owl_api<'a>(
        self,
        axiom: &Axiom,
        short_numbers: bool,
        renderer: impl Fn() -> Result<Renderer<'a>, RenderError>,
    ) -> bool {
        let opens = |class| Self::frame_opens(class, renderer());
        match axiom {
            Axiom::Declaration { annotations, .. } => annotations
                .as_slice()
                .iter()
                .all(|annotation| Self::is_skipped(annotation, short_numbers)),
            Axiom::SubClassOf { sub_class, .. } => opens(sub_class),
            Axiom::HasKey {
                class, properties, ..
            } => {
                let count =
                    properties.object_properties().len() + properties.data_properties().len();
                (self.key_commas || count == 1) && opens(class)
            }
            _ => true,
        }
    }

    /// Before it reads the frames, the OWL API looks for the name of each. It
    /// passes over two words for an annotation, its property and its value, and
    /// takes the next one for the name. So a value may not be several words.
    ///
    /// The depth of the annotations is that of a value that was made already.
    fn is_skipped(annotation: &Annotation, short_numbers: bool) -> bool {
        let is_one_word = match annotation.value() {
            AnnotationValue::Literal(literal) => Self::is_one_word(literal, short_numbers),
            AnnotationValue::Iri(_) | AnnotationValue::AnonymousIndividual(_) => true,
        };
        is_one_word
            && annotation
                .annotations()
                .as_slice()
                .iter()
                .all(|nested| Self::is_skipped(nested, short_numbers))
    }

    /// A language and a datatype are words of their own.
    fn is_one_word(literal: &OwlLiteral, short_numbers: bool) -> bool {
        let metadata = literal.metadata();
        let datatype = metadata.datatype().as_str();
        if datatype == RDF_PLAIN_LITERAL {
            let plain = OwlLiteral::from_plain_literal(literal.lexical());
            return matches!(plain.metadata().facets(), LiteralFacets::None);
        }
        matches!(metadata.facets(), LiteralFacets::None)
            && (datatype == OwlDatatype::String.as_str()
                || is_bare_boolean(literal)
                || short_numbers && ShortNumber::of(literal).is_some())
    }

    /// The same search takes the first word for the name of a class if a word
    /// follows that has a meaning of its own, unless that is one such as `some`
    /// or `and`. For `((`, `({` and `(inverse` the first bracket then is a
    /// class, and the expression cannot be read.
    fn frame_opens(class: &ClassExpression, renderer: Result<Renderer<'_>, RenderError>) -> bool {
        if matches!(class, ClassExpression::Named(_)) {
            return true;
        }
        let text = renderer.and_then(|mut renderer| {
            renderer.expression(class, Context::Description, 0)?;
            renderer.take()
        });
        text.is_ok_and(|text| {
            !["((", "({", "(inverse "]
                .iter()
                .any(|start| text.starts_with(start))
        })
    }
}
