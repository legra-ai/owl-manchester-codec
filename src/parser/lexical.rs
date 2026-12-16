use rdf_winnow::pn::{is_pn_chars, is_pn_chars_base, is_pn_chars_u};

pub(crate) fn valid_short(word: &str) -> bool {
    let local = if let Some((prefix, local)) = word.split_once(':') {
        if !prefix.is_empty()
            && (reserved(prefix) || frame_keyword(prefix) || !valid_name(prefix, is_pn_chars_base))
        {
            return false;
        }
        local
    } else {
        word
    };
    valid_local_name(local)
}

pub(crate) fn valid_local_name(name: &str) -> bool {
    valid_name(name, |ch| is_pn_chars_u(ch) || ch.is_ascii_digit())
}

pub(crate) fn valid_name(name: &str, valid_start: impl FnOnce(char) -> bool) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(valid_start)
        && !name.ends_with('.')
        && chars.all(|ch| is_pn_chars(ch) || ch == '.')
}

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

pub(crate) fn frame_keyword(word: &str) -> bool {
    matches!(
        word,
        "Prefix"
            | "Ontology"
            | "Import"
            | "Annotations"
            | "Class"
            | "Datatype"
            | "ObjectProperty"
            | "DataProperty"
            | "AnnotationProperty"
            | "Individual"
            | "SubClassOf"
            | "EquivalentTo"
            | "DisjointWith"
            | "DisjointUnionOf"
            | "HasKey"
            | "Domain"
            | "Range"
            | "Characteristics"
            | "SubPropertyOf"
            | "InverseOf"
            | "SubPropertyChain"
            | "Types"
            | "Facts"
            | "SameAs"
            | "DifferentFrom"
            | "EquivalentClasses"
            | "DisjointClasses"
            | "EquivalentProperties"
            | "DisjointProperties"
            | "SameIndividual"
            | "DifferentIndividuals"
    )
}

pub(crate) fn standard_prefix(prefix: &str) -> Option<&'static str> {
    match prefix {
        "rdf" => Some("http://www.w3.org/1999/02/22-rdf-syntax-ns#"),
        "rdfs" => Some("http://www.w3.org/2000/01/rdf-schema#"),
        "owl" => Some("http://www.w3.org/2002/07/owl#"),
        "xsd" => Some("http://www.w3.org/2001/XMLSchema#"),
        _ => None,
    }
}
