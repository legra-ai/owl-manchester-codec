use iri_rfc3987::Iri;
use owl_structural_model::{
    AnnotationSubject, Axiom, BlankNodeId, ClassExpression, EntityKind, Individual,
};

use super::{IndividualRelation, PropertyDescriptionClause, PropertyRelation};

#[derive(PartialEq, Eq)]
pub(super) enum Stage {
    Prefixes,
    Imports,
    OntologyAnnotations {
        next: bool,
    },
    Frame {
        subject: FrameSubject,
        next: Option<FrameList>,
        datatype_defined: bool,
    },
    Miscellaneous,
    Done,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum FrameSubject {
    Named(NamedSubject),
    Anonymous(BlankNodeId),
}

/// The named entity a frame is about. Its IRI can be moved into an axiom.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct NamedSubject {
    pub(super) kind: EntityKind,
    pub(super) iri: Iri<String>,
}

impl FrameSubject {
    pub(super) fn named(kind: EntityKind, iri: Iri<String>) -> Self {
        Self::Named(NamedSubject { kind, iri })
    }

    pub(super) fn kind(&self) -> EntityKind {
        match self {
            Self::Named(named) => named.kind,
            // Both forms use the individual-frame clause grammar.
            Self::Anonymous(_) => EntityKind::NamedIndividual,
        }
    }

    pub(super) fn into_named(self) -> NamedSubject {
        match self {
            Self::Named(named) => named,
            Self::Anonymous(_) => unreachable!("a non-individual frame has a named entity"),
        }
    }

    pub(super) fn into_iri(self) -> Iri<String> {
        self.into_named().iri
    }

    pub(super) fn into_individual(self) -> Individual {
        match self {
            Self::Named(named) => Individual::named(named.iri),
            Self::Anonymous(blank) => Individual::anonymous(blank),
        }
    }

    pub(super) fn into_annotation_subject(self) -> AnnotationSubject {
        match self {
            Self::Named(named) => AnnotationSubject::Iri(named.iri),
            Self::Anonymous(blank) => AnnotationSubject::AnonymousIndividual(blank),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FrameList {
    Class(ClassClause),
    Annotations,
    AnnotationProperty(AnnotationPropertyClause),
    PropertyDescription(PropertyDescriptionClause),
    PropertyRelation(PropertyRelation),
    PropertyCharacteristic,
    IndividualType,
    IndividualFact,
    IndividualRelation(IndividualRelation),
}

impl FrameList {
    pub(super) fn parse(kind: EntityKind, word: &str) -> Option<Self> {
        match (kind, word) {
            (_, "Annotations:") => Some(Self::Annotations),
            (EntityKind::NamedIndividual, "Types:") => Some(Self::IndividualType),
            (EntityKind::NamedIndividual, "Facts:") => Some(Self::IndividualFact),
            (EntityKind::NamedIndividual, "SameAs:") => {
                Some(Self::IndividualRelation(IndividualRelation::Same))
            }
            (EntityKind::NamedIndividual, "DifferentFrom:") => {
                Some(Self::IndividualRelation(IndividualRelation::Different))
            }
            (EntityKind::Class, word) => ClassClause::parse(word).map(Self::Class),
            (EntityKind::ObjectProperty, "Domain:") => Some(Self::PropertyDescription(
                PropertyDescriptionClause::ObjectDomain,
            )),
            (EntityKind::ObjectProperty, "Range:") => Some(Self::PropertyDescription(
                PropertyDescriptionClause::ObjectRange,
            )),
            (EntityKind::DataProperty, "Domain:") => Some(Self::PropertyDescription(
                PropertyDescriptionClause::DataDomain,
            )),
            (EntityKind::DataProperty, "Range:") => Some(Self::PropertyDescription(
                PropertyDescriptionClause::DataRange,
            )),
            (EntityKind::ObjectProperty | EntityKind::DataProperty, "SubPropertyOf:") => {
                Some(Self::PropertyRelation(PropertyRelation::SubPropertyOf))
            }
            (EntityKind::ObjectProperty | EntityKind::DataProperty, "EquivalentTo:") => {
                Some(Self::PropertyRelation(PropertyRelation::EquivalentTo))
            }
            (EntityKind::ObjectProperty | EntityKind::DataProperty, "DisjointWith:") => {
                Some(Self::PropertyRelation(PropertyRelation::DisjointWith))
            }
            (EntityKind::ObjectProperty, "InverseOf:") => {
                Some(Self::PropertyRelation(PropertyRelation::InverseOf))
            }
            (EntityKind::ObjectProperty | EntityKind::DataProperty, "Characteristics:") => {
                Some(Self::PropertyCharacteristic)
            }
            (EntityKind::AnnotationProperty, "Domain:") => {
                Some(Self::AnnotationProperty(AnnotationPropertyClause::Domain))
            }
            (EntityKind::AnnotationProperty, "Range:") => {
                Some(Self::AnnotationProperty(AnnotationPropertyClause::Range))
            }
            (EntityKind::AnnotationProperty, "SubPropertyOf:") => Some(Self::AnnotationProperty(
                AnnotationPropertyClause::SubPropertyOf,
            )),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AnnotationPropertyClause {
    Domain,
    Range,
    SubPropertyOf,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ClassClause {
    SubClassOf,
    EquivalentTo,
    DisjointWith,
}

impl ClassClause {
    pub(super) fn parse(word: &str) -> Option<Self> {
        match word {
            "SubClassOf:" => Some(Self::SubClassOf),
            "EquivalentTo:" => Some(Self::EquivalentTo),
            "DisjointWith:" => Some(Self::DisjointWith),
            _ => None,
        }
    }

    pub(super) fn axiom(self, subject: ClassExpression, object: ClassExpression) -> Axiom {
        match self {
            Self::SubClassOf => Axiom::sub_class_of(subject, object),
            Self::EquivalentTo => Axiom::equivalent_classes(vec![subject, object])
                .expect("binary Manchester clause supplies two operands"),
            Self::DisjointWith => Axiom::disjoint_classes(vec![subject, object])
                .expect("binary Manchester clause supplies two operands"),
        }
    }

    pub(super) fn spelling(self) -> &'static str {
        match self {
            Self::SubClassOf => "SubClassOf:",
            Self::EquivalentTo => "EquivalentTo:",
            Self::DisjointWith => "DisjointWith:",
        }
    }
}

pub(super) enum WholeClassAxiom {
    DisjointUnion(Iri<String>),
    EquivalentClasses,
    DisjointClasses,
}

impl WholeClassAxiom {
    pub(super) fn spelling(&self) -> &'static str {
        match self {
            Self::DisjointUnion(_) => "DisjointUnionOf:",
            Self::EquivalentClasses => "EquivalentClasses:",
            Self::DisjointClasses => "DisjointClasses:",
        }
    }
}

impl Stage {
    pub(super) fn expected(&self) -> &'static str {
        match self {
            Self::Prefixes => "Prefix: or Ontology:",
            Self::Imports => "Import:, Annotations:, ontology frame, or end of document",
            Self::OntologyAnnotations { .. } => "Annotations:, ontology frame, or end of document",
            Self::Frame { .. } => "frame clause, ontology frame, or end of document",
            Self::Miscellaneous => "ontology frame, miscellaneous axiom, or end of document",
            Self::Done => "end of document",
        }
    }
}
