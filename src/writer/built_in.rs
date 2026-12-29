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

    /// Whether OWL 2 defines `local` in the namespace of `prefix`.
    ///
    /// These are the names of `BuiltInEntity`, `ReservedAnnotationProperty` and
    /// `OwlDatatype`. A search through those lists for every datatype makes
    /// writing 5% slower.
    fn is_defined(prefix: StandardPrefix, local: &str) -> bool {
        match prefix {
            StandardPrefix::Rdf => matches!(local, "PlainLiteral" | "XMLLiteral"),
            StandardPrefix::Rdfs => matches!(
                local,
                "Literal" | "comment" | "isDefinedBy" | "label" | "seeAlso"
            ),
            StandardPrefix::Owl => matches!(
                local,
                "Nothing"
                    | "Thing"
                    | "backwardCompatibleWith"
                    | "bottomDataProperty"
                    | "bottomObjectProperty"
                    | "deprecated"
                    | "incompatibleWith"
                    | "priorVersion"
                    | "rational"
                    | "real"
                    | "topDataProperty"
                    | "topObjectProperty"
                    | "versionInfo"
            ),
            StandardPrefix::Xsd => matches!(
                local,
                "NCName"
                    | "NMTOKEN"
                    | "Name"
                    | "anyURI"
                    | "base64Binary"
                    | "boolean"
                    | "byte"
                    | "dateTime"
                    | "dateTimeStamp"
                    | "decimal"
                    | "double"
                    | "float"
                    | "hexBinary"
                    | "int"
                    | "integer"
                    | "language"
                    | "long"
                    | "negativeInteger"
                    | "nonNegativeInteger"
                    | "nonPositiveInteger"
                    | "normalizedString"
                    | "positiveInteger"
                    | "short"
                    | "string"
                    | "token"
                    | "unsignedByte"
                    | "unsignedInt"
                    | "unsignedLong"
                    | "unsignedShort"
            ),
        }
    }

    /// The label of the prefix, the colon, and the local name.
    pub(crate) const fn parts(self) -> [&'a str; 3] {
        [self.prefix.label(), ":", self.local]
    }
}
