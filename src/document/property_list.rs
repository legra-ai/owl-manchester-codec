use iri_rfc3987::Iri;
use owl_structural_model::{Axiom, AxiomAnnotations, ObjectPropertyExpression};
use tokio::io::AsyncRead;

use super::{
    DocumentEvent, KeyProperty, ManchesterReader, ReadError, Stage, unannotated_list_operand,
};

/// A miscellaneous `EquivalentProperties:` or `DisjointProperties:` list.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PropertyList {
    Equivalent,
    Disjoint,
}

/// Operands of one property list, all of the role the first operand fixed.
enum Operands {
    Object(Vec<ObjectPropertyExpression>),
    Data(Vec<Iri<String>>),
}

impl PropertyList {
    pub(super) fn parse(word: &str) -> Option<Self> {
        match word {
            "EquivalentProperties:" => Some(Self::Equivalent),
            "DisjointProperties:" => Some(Self::Disjoint),
            _ => None,
        }
    }

    fn spelling(self) -> &'static str {
        match self {
            Self::Equivalent => "EquivalentProperties:",
            Self::Disjoint => "DisjointProperties:",
        }
    }

    fn axiom(self, operands: Operands) -> Axiom {
        match (self, operands) {
            (Self::Equivalent, Operands::Object(list)) => Axiom::equivalent_object_properties(list),
            (Self::Disjoint, Operands::Object(list)) => Axiom::disjoint_object_properties(list),
            (Self::Equivalent, Operands::Data(list)) => Axiom::equivalent_data_properties(list),
            (Self::Disjoint, Operands::Data(list)) => Axiom::disjoint_data_properties(list),
        }
        .expect("a property list contains at least two source operands")
    }
}

impl Operands {
    fn len(&self) -> usize {
        match self {
            Self::Object(list) => list.len(),
            Self::Data(list) => list.len(),
        }
    }

    /// Append an operand, refusing a role that differs from the list's role.
    fn push(&mut self, property: KeyProperty, offset: usize) -> Result<(), ReadError> {
        match (self, property) {
            (Self::Object(list), KeyProperty::Object(property)) => list.push(property),
            (Self::Data(list), KeyProperty::Data(property)) => list.push(property),
            _ => {
                return Err(ReadError::Syntax {
                    expected: "properties of one role in a property list",
                    offset,
                });
            }
        }
        Ok(())
    }
}

impl From<KeyProperty> for Operands {
    fn from(property: KeyProperty) -> Self {
        match property {
            KeyProperty::Object(property) => Self::Object(vec![property]),
            KeyProperty::Data(property) => Self::Data(vec![property]),
        }
    }
}

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    /// Read one bounded property list and emit a single axiom. The property
    /// resolver separates object from data properties.
    pub(super) async fn property_list(
        &mut self,
        list: PropertyList,
        offset: usize,
    ) -> Result<DocumentEvent, ReadError> {
        if self.class_expressions.is_none() {
            return Err(ReadError::Unsupported {
                keyword: list.spelling().to_owned(),
                offset,
            });
        }
        let limit = self.axiom_operand_limit.get();
        let mut operands: Option<Operands> = None;
        let mut axiom_annotations = AxiomAnnotations::empty();
        loop {
            let count = operands.as_ref().map_or(0, Operands::len);
            if count == limit {
                return Err(ReadError::AxiomOperandLimit { limit, offset });
            }
            let start = self.lexer.start_item();
            let (annotations, token) = self.annotated_token("property operand").await?;
            let operand_offset = token.offset;
            let property = self.key_property(token).await?;
            match operands.as_mut() {
                None => {
                    axiom_annotations = annotations;
                    operands = Some(property.into());
                }
                Some(operands) => {
                    unannotated_list_operand(&annotations, start)?;
                    operands.push(property, operand_offset)?;
                }
            }
            let boundary = self.lexer.next().await?;
            if !self.list_continues(boundary, None)? {
                break;
            }
        }
        let operands = operands.expect("the loop reads at least one operand");
        if operands.len() < 2 {
            return Err(ReadError::Syntax {
                expected: "at least two property operands",
                offset,
            });
        }
        self.stage = Stage::Miscellaneous;
        Ok(DocumentEvent::Axiom(Box::new(
            list.axiom(operands).with_annotations(axiom_annotations),
        )))
    }
}
