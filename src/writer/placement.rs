use owl_structural_model::{
    AnnotationSubject, Axiom, AxiomAnnotations, ClassExpression, Entity, EntityKind, Individual,
    ObjectPropertyExpression, SubObjectPropertyExpression,
};

use super::{
    WriterForms,
    clause::{Clause, FactTarget},
    miscellaneous::Miscellaneous,
    refusal::{About, Refusal},
    subject::FrameSubject,
};

/// Where one axiom goes in a Manchester document.
pub(super) enum Placement<'a> {
    /// A frame header, which the reader maps back to this declaration.
    Declaration {
        entity: &'a Entity,
        annotations: &'a AxiomAnnotations,
    },
    /// One clause of the frame for `subject`.
    Clause {
        subject: FrameSubject,
        clause: Clause<'a>,
    },
    /// One clause of a frame about a class expression, a form of the OWL API.
    ExpressionClause {
        class: &'a ClassExpression,
        clause: Clause<'a>,
    },
    /// A standalone axiom.
    Miscellaneous(Miscellaneous<'a>),
}

impl<'a> Placement<'a> {
    /// Choose the placement of `axiom` given the currently open frame.
    ///
    /// Binary equivalence, disjointness and individual relations become a
    /// clause of the open frame when one operand is its subject, and
    /// miscellaneous axioms otherwise.
    pub(super) fn of(
        axiom: &'a Axiom,
        open: Option<&FrameSubject>,
        forms: WriterForms,
    ) -> Result<Self, Refusal<'a>> {
        use Axiom::*;
        Ok(match axiom {
            Declaration {
                entity,
                annotations,
            } => {
                if !annotations.is_empty() && !forms.owl_api {
                    return Refusal::no_form("an annotated declaration", About::Entity(entity));
                }
                Self::Declaration {
                    entity,
                    annotations,
                }
            }
            SubClassOf {
                sub_class,
                super_class,
                ..
            } => Self::class(
                forms,
                sub_class,
                Clause::SubClassOf(super_class),
                "a general class axiom",
            )?,
            EquivalentClasses { classes, .. } => {
                match FrameSubject::open_pair(classes, open, FrameSubject::class) {
                    Some((subject, other)) => Self::clause(subject, Clause::EquivalentClass(other)),
                    None => Self::Miscellaneous(Miscellaneous::EquivalentClasses(classes)),
                }
            }
            DisjointClasses { classes, .. } => {
                match FrameSubject::open_pair(classes, open, FrameSubject::class) {
                    Some((subject, other)) => Self::clause(subject, Clause::DisjointClass(other)),
                    None => Self::Miscellaneous(Miscellaneous::DisjointClasses(classes)),
                }
            }
            DisjointUnion { class, classes, .. } => Self::clause(
                FrameSubject::new(EntityKind::Class, class),
                Clause::DisjointUnionOf(classes),
            ),
            HasKey {
                class, properties, ..
            } => Self::class(
                forms,
                class,
                Clause::HasKey {
                    properties,
                    separator: forms.key_separator(),
                },
                "a key on a class expression",
            )?,
            SubObjectPropertyOf {
                sub_property,
                super_property,
                ..
            } => match sub_property {
                SubObjectPropertyExpression::Property(property) => Self::object(
                    property,
                    Clause::SubObjectProperty(super_property),
                    "an inverse subproperty",
                )?,
                SubObjectPropertyExpression::Chain(chain) => Self::object(
                    super_property,
                    Clause::SubPropertyChain(chain.as_slice()),
                    "a property chain with an inverse superproperty",
                )?,
            },
            FunctionalObjectProperty { property, .. } => {
                Self::characteristic(property, "Functional")?
            }
            InverseFunctionalObjectProperty { property, .. } => {
                Self::characteristic(property, "InverseFunctional")?
            }
            ReflexiveObjectProperty { property, .. } => {
                Self::characteristic(property, "Reflexive")?
            }
            IrreflexiveObjectProperty { property, .. } => {
                Self::characteristic(property, "Irreflexive")?
            }
            SymmetricObjectProperty { property, .. } => {
                Self::characteristic(property, "Symmetric")?
            }
            AsymmetricObjectProperty { property, .. } => {
                Self::characteristic(property, "Asymmetric")?
            }
            TransitiveObjectProperty { property, .. } => {
                Self::characteristic(property, "Transitive")?
            }
            EquivalentObjectProperties { properties, .. } => {
                match FrameSubject::open_pair(properties, open, FrameSubject::object_property) {
                    Some((subject, other)) => {
                        Self::clause(subject, Clause::EquivalentObjectProperty(other))
                    }
                    None => {
                        Self::Miscellaneous(Miscellaneous::EquivalentObjectProperties(properties))
                    }
                }
            }
            DisjointObjectProperties { properties, .. } => {
                match FrameSubject::open_pair(properties, open, FrameSubject::object_property) {
                    Some((subject, other)) => {
                        Self::clause(subject, Clause::DisjointObjectProperty(other))
                    }
                    None => {
                        Self::Miscellaneous(Miscellaneous::DisjointObjectProperties(properties))
                    }
                }
            }
            InverseObjectProperties { properties, .. } => {
                let pair = properties.as_slice();
                match FrameSubject::open_pair(pair, open, FrameSubject::object_property) {
                    Some((subject, other)) => Self::clause(subject, Clause::InverseOf(other)),
                    None => match (&pair[0], &pair[1]) {
                        (subject @ ObjectPropertyExpression::Named(_), other)
                        | (other, subject @ ObjectPropertyExpression::Named(_)) => {
                            Self::object(subject, Clause::InverseOf(other), "")?
                        }
                        _ => {
                            return Refusal::no_form(
                                "an inverse pair of inverse properties",
                                About::Property(&pair[0]),
                            );
                        }
                    },
                }
            }
            ObjectPropertyDomain {
                property, domain, ..
            } => Self::object(
                property,
                Clause::ClassDomain(domain),
                "an inverse property domain",
            )?,
            ObjectPropertyRange {
                property, range, ..
            } => Self::object(
                property,
                Clause::ClassRange(range),
                "an inverse property range",
            )?,
            SubDataPropertyOf {
                sub_property,
                super_property,
                ..
            } => Self::data(sub_property, Clause::SubDataProperty(super_property)),
            EquivalentDataProperties { properties, .. } => {
                match FrameSubject::open_pair(properties, open, |iri| {
                    Some(FrameSubject::new(EntityKind::DataProperty, iri))
                }) {
                    Some((subject, other)) => {
                        Self::clause(subject, Clause::EquivalentDataProperty(other))
                    }
                    None => {
                        Self::Miscellaneous(Miscellaneous::EquivalentDataProperties(properties))
                    }
                }
            }
            DisjointDataProperties { properties, .. } => {
                match FrameSubject::open_pair(properties, open, |iri| {
                    Some(FrameSubject::new(EntityKind::DataProperty, iri))
                }) {
                    Some((subject, other)) => {
                        Self::clause(subject, Clause::DisjointDataProperty(other))
                    }
                    None => Self::Miscellaneous(Miscellaneous::DisjointDataProperties(properties)),
                }
            }
            DataPropertyDomain {
                property, domain, ..
            } => Self::data(property, Clause::ClassDomain(domain)),
            DataPropertyRange {
                property, range, ..
            } => Self::data(property, Clause::DataRange(range)),
            FunctionalDataProperty { property, .. } => {
                Self::data(property, Clause::Characteristic("Functional"))
            }
            DatatypeDefinition {
                datatype, range, ..
            } => Self::clause(
                FrameSubject::new(EntityKind::Datatype, datatype),
                Clause::DatatypeDefinition(range),
            ),
            SameIndividual { individuals, .. } => {
                match FrameSubject::open_pair(individuals, open, |individual| {
                    Some(FrameSubject::individual(individual))
                }) {
                    Some((subject, other)) => Self::clause(subject, Clause::SameAs(other)),
                    None => Self::Miscellaneous(Miscellaneous::SameIndividual(individuals)),
                }
            }
            DifferentIndividuals { individuals, .. } => {
                match FrameSubject::open_pair(individuals, open, |individual| {
                    Some(FrameSubject::individual(individual))
                }) {
                    Some((subject, other)) => Self::clause(subject, Clause::DifferentFrom(other)),
                    None => Self::Miscellaneous(Miscellaneous::DifferentIndividuals(individuals)),
                }
            }
            ClassAssertion {
                class, individual, ..
            } => Self::clause(FrameSubject::individual(individual), Clause::Types(class)),
            ObjectPropertyAssertion {
                property,
                source,
                target,
                ..
            } => Self::object_fact(false, property, source, target)?,
            NegativeObjectPropertyAssertion {
                property,
                source,
                target,
                ..
            } => Self::object_fact(true, property, source, target)?,
            DataPropertyAssertion {
                property,
                source,
                value,
                ..
            } => Self::data_fact(false, property, source, value),
            NegativeDataPropertyAssertion {
                property,
                source,
                value,
                ..
            } => Self::data_fact(true, property, source, value),
            AnnotationAssertion {
                property,
                subject,
                value,
                ..
            } => {
                let subject = match subject {
                    AnnotationSubject::AnonymousIndividual(blank) => {
                        FrameSubject::Anonymous(blank.clone())
                    }
                    AnnotationSubject::Iri(iri) => match open {
                        Some(open) if open.has_iri(iri) => open.clone(),
                        _ => return Err(Refusal::UnframedAnnotation),
                    },
                };
                Self::clause(subject, Clause::Annotation { property, value })
            }
            SubAnnotationPropertyOf {
                sub_property,
                super_property,
                ..
            } => Self::annotation_property(
                sub_property,
                Clause::SubAnnotationProperty(super_property),
            ),
            AnnotationPropertyDomain {
                property, domain, ..
            } => Self::annotation_property(property, Clause::AnnotationPropertyDomain(domain)),
            AnnotationPropertyRange {
                property, range, ..
            } => Self::annotation_property(property, Clause::AnnotationPropertyRange(range)),
        })
    }
}

impl<'a> Placement<'a> {
    fn clause(subject: FrameSubject, clause: Clause<'a>) -> Self {
        Self::Clause { subject, clause }
    }

    fn class(
        forms: WriterForms,
        class: &'a ClassExpression,
        clause: Clause<'a>,
        construct: &'static str,
    ) -> Result<Self, Refusal<'a>> {
        match FrameSubject::class(class) {
            Some(subject) => Ok(Self::clause(subject, clause)),
            None if forms.owl_api => Ok(Self::ExpressionClause { class, clause }),
            None => Refusal::no_form(construct, About::Class(class)),
        }
    }

    fn object(
        property: &'a ObjectPropertyExpression,
        clause: Clause<'a>,
        construct: &'static str,
    ) -> Result<Self, Refusal<'a>> {
        match FrameSubject::object_property(property) {
            Some(subject) => Ok(Self::clause(subject, clause)),
            None => Refusal::no_form(construct, About::Property(property)),
        }
    }

    fn characteristic(
        property: &'a ObjectPropertyExpression,
        characteristic: &'static str,
    ) -> Result<Self, Refusal<'a>> {
        Self::object(
            property,
            Clause::Characteristic(characteristic),
            "a characteristic of an inverse property",
        )
    }

    fn data(property: &iri_rfc3987::Iri<String>, clause: Clause<'a>) -> Self {
        Self::clause(
            FrameSubject::new(EntityKind::DataProperty, property),
            clause,
        )
    }

    fn annotation_property(property: &iri_rfc3987::Iri<String>, clause: Clause<'a>) -> Self {
        Self::clause(
            FrameSubject::new(EntityKind::AnnotationProperty, property),
            clause,
        )
    }

    fn object_fact(
        negative: bool,
        property: &'a ObjectPropertyExpression,
        source: &Individual,
        target: &'a Individual,
    ) -> Result<Self, Refusal<'a>> {
        let ObjectPropertyExpression::Named(property) = property else {
            return Refusal::no_form("a fact with an inverse property", About::Property(property));
        };
        Ok(Self::clause(
            FrameSubject::individual(source),
            Clause::Fact {
                negative,
                property,
                target: FactTarget::Individual(target),
            },
        ))
    }

    fn data_fact(
        negative: bool,
        property: &'a iri_rfc3987::Iri<String>,
        source: &Individual,
        value: &'a owl_structural_model::OwlLiteral,
    ) -> Self {
        Self::clause(
            FrameSubject::individual(source),
            Clause::Fact {
                negative,
                property,
                target: FactTarget::Literal(value),
            },
        )
    }
}
