/// Whether `word`, as written, is a keyword and so no simple IRI.
pub(crate) fn reserved(word: &str) -> bool {
    word.strip_suffix(':').is_some_and(frame_keyword)
        || matches!(
            word,
            "not"
                | "and"
                | "or"
                | "that"
                | "some"
                | "only"
                | "value"
                | "min"
                | "max"
                | "exactly"
                | "Self"
                | "inverse"
                | "o"
                | "integer"
                | "decimal"
                | "float"
                | "string"
                | "length"
                | "minLength"
                | "maxLength"
                | "pattern"
                | "langRange"
                | "Class"
                | "Datatype"
                | "ObjectProperty"
                | "DataProperty"
                | "AnnotationProperty"
                | "NamedIndividual"
                | "Functional"
                | "InverseFunctional"
                | "Reflexive"
                | "Irreflexive"
                | "Symmetric"
                | "Asymmetric"
                | "Transitive"
        )
}

/// The keyword `prefix:` of the W3C grammar, if it is one.
pub(crate) fn keyword(prefix: &str) -> Option<&'static str> {
    Some(match prefix {
        "AnnotationProperty" => "AnnotationProperty:",
        "Annotations" => "Annotations:",
        "Characteristics" => "Characteristics:",
        "Class" => "Class:",
        "DataProperty" => "DataProperty:",
        "Datatype" => "Datatype:",
        "DifferentFrom" => "DifferentFrom:",
        "DifferentIndividuals" => "DifferentIndividuals:",
        "DisjointClasses" => "DisjointClasses:",
        "DisjointProperties" => "DisjointProperties:",
        "DisjointUnionOf" => "DisjointUnionOf:",
        "DisjointWith" => "DisjointWith:",
        "Domain" => "Domain:",
        "EquivalentClasses" => "EquivalentClasses:",
        "EquivalentProperties" => "EquivalentProperties:",
        "EquivalentTo" => "EquivalentTo:",
        "Facts" => "Facts:",
        "HasKey" => "HasKey:",
        "Import" => "Import:",
        "Individual" => "Individual:",
        "InverseOf" => "InverseOf:",
        "ObjectProperty" => "ObjectProperty:",
        "Ontology" => "Ontology:",
        "Prefix" => "Prefix:",
        "Range" => "Range:",
        "SameAs" => "SameAs:",
        "SameIndividual" => "SameIndividual:",
        "SubClassOf" => "SubClassOf:",
        "SubPropertyChain" => "SubPropertyChain:",
        "SubPropertyOf" => "SubPropertyOf:",
        "Types" => "Types:",
        _ => return None,
    })
}

/// Whether `word:` is a keyword, and so no prefix.
pub(crate) fn frame_keyword(word: &str) -> bool {
    keyword(word).is_some()
}
