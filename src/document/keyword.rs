use owl_structural_model::EntityKind;

pub(super) fn ontology_body(word: &str) -> bool {
    word == "Annotations:" || entity_kind(word).is_some() || miscellaneous(word)
}

pub(super) fn entity_kind(word: &str) -> Option<EntityKind> {
    match word {
        "Datatype:" => Some(EntityKind::Datatype),
        "Class:" => Some(EntityKind::Class),
        "ObjectProperty:" => Some(EntityKind::ObjectProperty),
        "DataProperty:" => Some(EntityKind::DataProperty),
        "AnnotationProperty:" => Some(EntityKind::AnnotationProperty),
        "Individual:" => Some(EntityKind::NamedIndividual),
        _ => None,
    }
}

pub(super) fn miscellaneous(word: &str) -> bool {
    matches!(
        word,
        "EquivalentClasses:"
            | "DisjointClasses:"
            | "EquivalentProperties:"
            | "DisjointProperties:"
            | "SameIndividual:"
            | "DifferentIndividuals:"
    )
}

pub(super) fn frame_clause(kind: EntityKind, word: &str) -> bool {
    if word == "Annotations:" {
        return true;
    }
    match kind {
        EntityKind::Datatype => word == "EquivalentTo:",
        EntityKind::Class => matches!(
            word,
            "SubClassOf:" | "EquivalentTo:" | "DisjointWith:" | "DisjointUnionOf:" | "HasKey:"
        ),
        EntityKind::ObjectProperty => matches!(
            word,
            "Domain:"
                | "Range:"
                | "Characteristics:"
                | "SubPropertyOf:"
                | "EquivalentTo:"
                | "DisjointWith:"
                | "InverseOf:"
                | "SubPropertyChain:"
        ),
        EntityKind::DataProperty => matches!(
            word,
            "Domain:"
                | "Range:"
                | "Characteristics:"
                | "SubPropertyOf:"
                | "EquivalentTo:"
                | "DisjointWith:"
        ),
        EntityKind::AnnotationProperty => matches!(word, "Domain:" | "Range:" | "SubPropertyOf:"),
        EntityKind::NamedIndividual => {
            matches!(word, "Types:" | "Facts:" | "SameAs:" | "DifferentFrom:")
        }
    }
}
