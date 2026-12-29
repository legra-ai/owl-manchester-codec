//! [`BuiltInName`]: a name that OWL 2 itself defines.

use iri_rfc3987::Iri;

use crate::prefixes::StandardPrefix;

/// A name that OWL 2 itself defines, such as `owl:Thing`, `rdfs:label` or
/// `xsd:integer`.
///
/// It always has its standard prefix, which the grammar pre-defines. The OWL
/// API knows `owl:Thing` and `rdfs:label` in this spelling only.
#[derive(Clone, Copy)]
pub(crate) struct BuiltInName<'a> {
    prefix: StandardPrefix,
    local: &'a str,
}

impl<'a> BuiltInName<'a> {
    #[inline]
    pub(crate) fn of(iri: &'a Iri<String>) -> Option<Self> {
        let (prefix, local) = StandardPrefix::split(iri.as_str())?;
        Self::is_defined(prefix, local).then_some(Self { prefix, local })
    }

    /// The label of the prefix, the colon, and the local name.
    pub(crate) const fn parts(self) -> [&'a str; 3] {
        [self.prefix.label(), ":", self.local]
    }
}

/// Makes from one list of names the comparison and, for the test, the list.
macro_rules! defined_names {
    ($($prefix:ident => $($name:literal)|+;)+) => {
        impl BuiltInName<'_> {
            /// Whether OWL 2 defines `local` in the namespace of `prefix`.
            ///
            /// These are the names of `BuiltInEntity`,
            /// `ReservedAnnotationProperty` and `OwlDatatype`. A search through
            /// those lists for every datatype makes writing 5% slower.
            fn is_defined(prefix: StandardPrefix, local: &str) -> bool {
                match prefix {
                    $(StandardPrefix::$prefix => matches!(local, $($name)|+),)+
                }
            }

            #[cfg(test)]
            const DEFINED: &[(StandardPrefix, &str)] =
                &[$($((StandardPrefix::$prefix, $name),)+)+];
        }
    };
}

defined_names! {
    Rdf =>
        "PlainLiteral" | "XMLLiteral";
    Rdfs =>
        "Literal" | "comment" | "isDefinedBy" | "label" | "seeAlso";
    Owl =>
        "Nothing" | "Thing" | "backwardCompatibleWith" | "bottomDataProperty"
            | "bottomObjectProperty" | "deprecated" | "incompatibleWith"
            | "priorVersion" | "rational" | "real" | "topDataProperty"
            | "topObjectProperty" | "versionInfo";
    Xsd =>
        "NCName" | "NMTOKEN" | "Name" | "anyURI" | "base64Binary" | "boolean" | "byte"
            | "dateTime" | "dateTimeStamp" | "decimal" | "double" | "float"
            | "hexBinary" | "int" | "integer" | "language" | "long" | "negativeInteger"
            | "nonNegativeInteger" | "nonPositiveInteger" | "normalizedString"
            | "positiveInteger" | "short" | "string" | "token" | "unsignedByte"
            | "unsignedInt" | "unsignedLong" | "unsignedShort";
}

#[cfg(test)]
mod tests {
    use owl_structural_model::{
        BuiltInEntity, OwlDatatype, ReservedAnnotationProperty, VocabularyTerm,
    };

    use super::*;

    fn iri(text: &str) -> Iri<String> {
        Iri::parse_owned(text.to_owned()).unwrap()
    }

    /// The names here are those of the three lists of the model: none is
    /// missing, and there is no other.
    #[test]
    fn the_names_are_those_of_the_model() {
        let model = BuiltInEntity::ALL
            .map(BuiltInEntity::as_str)
            .into_iter()
            .chain(ReservedAnnotationProperty::ALL.map(ReservedAnnotationProperty::as_str))
            .chain(OwlDatatype::ALL.map(OwlDatatype::as_str));
        for name in model {
            assert!(BuiltInName::of(&iri(name)).is_some(), "{name} is missing");
        }
        for (prefix, local) in BuiltInName::DEFINED {
            let name = iri(&format!("{}{local}", prefix.namespace()));
            assert!(
                BuiltInEntity::from_iri(&name).is_some()
                    || ReservedAnnotationProperty::from_iri(&name).is_some()
                    || OwlDatatype::from_iri(&name).is_some(),
                "{name} is not in the model"
            );
        }
    }
}
