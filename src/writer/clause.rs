use iri_rfc3987::Iri;
use owl_structural_model::{
    AnnotationValue, ClassExpression, DataRange, Individual, KeyProperties,
    ObjectPropertyExpression, OwlLiteral,
};

use crate::{
    RenderError,
    render::{Context, Group, Renderer},
};

/// One frame clause: its keyword and a single operand.
///
/// Every clause carries exactly one axiom, so the reader emits the same axiom
/// for the clause and its leading annotations.
pub(super) enum Clause<'a> {
    SubClassOf(&'a ClassExpression),
    EquivalentClass(&'a ClassExpression),
    DisjointClass(&'a ClassExpression),
    DisjointUnionOf(&'a [ClassExpression]),
    HasKey {
        properties: &'a KeyProperties,
        /// What stands between two of them.
        separator: &'static str,
    },
    ClassDomain(&'a ClassExpression),
    ClassRange(&'a ClassExpression),
    DataRange(&'a DataRange),
    DatatypeDefinition(&'a DataRange),
    SubObjectProperty(&'a ObjectPropertyExpression),
    EquivalentObjectProperty(&'a ObjectPropertyExpression),
    DisjointObjectProperty(&'a ObjectPropertyExpression),
    InverseOf(&'a ObjectPropertyExpression),
    SubPropertyChain(&'a [ObjectPropertyExpression]),
    SubDataProperty(&'a Iri<String>),
    EquivalentDataProperty(&'a Iri<String>),
    DisjointDataProperty(&'a Iri<String>),
    Characteristic(&'static str),
    Types(&'a ClassExpression),
    Fact {
        negative: bool,
        property: &'a Iri<String>,
        target: FactTarget<'a>,
    },
    SameAs(&'a Individual),
    DifferentFrom(&'a Individual),
    Annotation {
        property: &'a Iri<String>,
        value: &'a AnnotationValue,
    },
    AnnotationPropertyDomain(&'a Iri<String>),
    AnnotationPropertyRange(&'a Iri<String>),
    SubAnnotationProperty(&'a Iri<String>),
}

pub(super) enum FactTarget<'a> {
    Individual(&'a Individual),
    Literal(&'a OwlLiteral),
}

impl Clause<'_> {
    pub(super) fn is_datatype_definition(&self) -> bool {
        matches!(self, Self::DatatypeDefinition(_))
    }

    pub(super) const fn is_annotation(&self) -> bool {
        matches!(self, Self::Annotation { .. })
    }

    /// Whether the OWL API 4.5 and 5.5 refuse `Annotations:` behind this clause
    /// of the same frame. The grammar allows it. They do so in class frames
    /// only, and not behind `DisjointUnionOf:`.
    pub(super) const fn ends_annotations(&self) -> bool {
        matches!(
            self,
            Self::SubClassOf(_)
                | Self::EquivalentClass(_)
                | Self::DisjointClass(_)
                | Self::HasKey { .. }
        )
    }

    fn keyword(&self) -> &'static str {
        match self {
            Self::SubClassOf(_) => "SubClassOf:",
            Self::EquivalentClass(_)
            | Self::DatatypeDefinition(_)
            | Self::EquivalentObjectProperty(_)
            | Self::EquivalentDataProperty(_) => "EquivalentTo:",
            Self::DisjointClass(_)
            | Self::DisjointObjectProperty(_)
            | Self::DisjointDataProperty(_) => "DisjointWith:",
            Self::DisjointUnionOf(_) => "DisjointUnionOf:",
            Self::HasKey { .. } => "HasKey:",
            Self::ClassDomain(_) | Self::AnnotationPropertyDomain(_) => "Domain:",
            Self::ClassRange(_) | Self::DataRange(_) | Self::AnnotationPropertyRange(_) => "Range:",
            Self::SubObjectProperty(_)
            | Self::SubDataProperty(_)
            | Self::SubAnnotationProperty(_) => "SubPropertyOf:",
            Self::InverseOf(_) => "InverseOf:",
            Self::SubPropertyChain(_) => "SubPropertyChain:",
            Self::Characteristic(_) => "Characteristics:",
            Self::Types(_) => "Types:",
            Self::Fact { .. } => "Facts:",
            Self::SameAs(_) => "SameAs:",
            Self::DifferentFrom(_) => "DifferentFrom:",
            Self::Annotation { .. } => "Annotations:",
        }
    }

    /// Write the indented clause keyword, `annotations`, the operand and a newline.
    pub(super) fn render(
        &self,
        renderer: &mut Renderer<'_>,
        annotations: &owl_structural_model::AxiomAnnotations,
    ) -> Result<(), RenderError> {
        renderer.push("    ")?;
        renderer.push(self.keyword())?;
        renderer.push(" ")?;
        renderer.start(Group::Body);
        renderer.leading_annotations(annotations)?;
        self.operand(renderer)?;
        renderer.end();
        renderer.push("\n")
    }

    fn operand(&self, renderer: &mut Renderer<'_>) -> Result<(), RenderError> {
        match self {
            Self::SubClassOf(class)
            | Self::EquivalentClass(class)
            | Self::DisjointClass(class)
            | Self::ClassDomain(class)
            | Self::ClassRange(class)
            | Self::Types(class) => renderer.expression(class, Context::Description, 0),
            Self::DataRange(range) | Self::DatatypeDefinition(range) => {
                renderer.range(range, Context::Description, 0)
            }
            Self::DisjointUnionOf(classes) => renderer.class_list(classes),
            Self::HasKey {
                properties,
                separator,
            } => renderer.key(properties, separator),
            Self::SubObjectProperty(property)
            | Self::EquivalentObjectProperty(property)
            | Self::DisjointObjectProperty(property)
            | Self::InverseOf(property) => renderer.property(property),
            Self::SubPropertyChain(members) => {
                renderer.separated(members, " ", "o ", Renderer::property)
            }
            Self::SubDataProperty(iri)
            | Self::EquivalentDataProperty(iri)
            | Self::DisjointDataProperty(iri)
            | Self::SubAnnotationProperty(iri) => renderer.iri(iri),
            // The OWL API refuses a prefixed name here.
            Self::AnnotationPropertyDomain(iri) | Self::AnnotationPropertyRange(iri) => {
                renderer.full_iri(iri)
            }
            Self::Characteristic(word) => renderer.push(word),
            Self::Fact {
                negative,
                property,
                target,
            } => {
                if *negative {
                    renderer.push("not ")?;
                }
                renderer.iri(property)?;
                renderer.push(" ")?;
                match target {
                    FactTarget::Individual(individual) => renderer.individual(individual),
                    FactTarget::Literal(literal) => renderer.literal(literal),
                }
            }
            Self::SameAs(individual) | Self::DifferentFrom(individual) => {
                renderer.individual(individual)
            }
            Self::Annotation { property, value } => {
                renderer.iri(property)?;
                renderer.push(" ")?;
                renderer.annotation_value(value)
            }
        }
    }
}

impl Renderer<'_> {
    pub(super) fn class_list(&mut self, classes: &[ClassExpression]) -> Result<(), RenderError> {
        self.separated(classes, ", ", "", |renderer, class| {
            renderer.start(Group::Hanging);
            renderer.expression(class, Context::Description, 0)?;
            renderer.end();
            Ok(())
        })
    }

    /// Write `items` with a separator, which ends a line, and an operator,
    /// which starts one, between them.
    pub(super) fn separated<T>(
        &mut self,
        items: &[T],
        separator: &str,
        operator: &str,
        mut render: impl FnMut(&mut Self, &T) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        for (index, item) in items.iter().enumerate() {
            if index != 0 {
                self.push(separator)?;
                self.part();
                self.push(operator)?;
            }
            render(self, item)?;
        }
        Ok(())
    }

    /// Keys list object properties, then data properties.
    fn key(&mut self, properties: &KeyProperties, separator: &str) -> Result<(), RenderError> {
        self.separated(
            properties.object_properties(),
            separator,
            "",
            Renderer::property,
        )?;
        if !properties.object_properties().is_empty() && !properties.data_properties().is_empty() {
            self.push(separator)?;
            self.part();
        }
        self.separated(properties.data_properties(), separator, "", Renderer::iri)
    }
}
