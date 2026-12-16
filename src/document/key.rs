use iri_rfc3987::Iri;
use owl_structural_model::{
    Axiom, AxiomAnnotations, ClassExpression, EntityKind, KeyProperties, ObjectPropertyExpression,
};
use tokio::io::AsyncRead;

use crate::NameRole;

use super::{DocumentEvent, Kind, ManchesterReader, ReadError, Token, frame_clause, ontology_body};

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    pub(super) async fn has_key(
        &mut self,
        class: Iri<String>,
        offset: usize,
    ) -> Result<DocumentEvent, ReadError> {
        if self.class_expressions.is_none() {
            return Err(ReadError::Unsupported {
                keyword: "HasKey:".to_owned(),
                offset,
            });
        }
        let limit = self.axiom_operand_limit.get();
        let mut objects = Vec::new();
        let mut data = Vec::new();
        let mut annotations = AxiomAnnotations::empty();
        while let Some(token) = self.lexer.next().await? {
            let count = objects.len() + data.len();
            if let Kind::Word(word) = &token.kind {
                if count == 0 && annotations.is_empty() && word == "Annotations:" {
                    annotations = self.operand_annotation_list().await?;
                    continue;
                }
                if ontology_body(word) || frame_clause(EntityKind::Class, word) {
                    self.lookahead = Some(token);
                    break;
                }
            }
            if count == limit {
                return Err(ReadError::AxiomOperandLimit { limit, offset });
            }
            match self.key_property(token).await? {
                KeyProperty::Object(property) => objects.push(property),
                KeyProperty::Data(property) => data.push(property),
            }
        }
        if objects.is_empty() && data.is_empty() {
            return Err(ReadError::Syntax {
                expected: "at least one key property expression",
                offset,
            });
        }
        let properties = KeyProperties::try_new(objects, data)
            .expect("a checked HasKey list contains at least one property");
        Ok(DocumentEvent::Axiom(Box::new(
            Axiom::has_key(ClassExpression::named(class), properties).with_annotations(annotations),
        )))
    }

    pub(super) async fn key_property(&mut self, token: Token) -> Result<KeyProperty, ReadError> {
        let (iri, inverse, offset) = self.property_iri(token).await?;
        let resolve = &mut self
            .class_expressions
            .as_mut()
            .expect("key property resolution enabled")
            .resolve_property;

        let object = resolve(&iri, NameRole::ObjectProperty);
        let data = !inverse && resolve(&iri, NameRole::DataProperty);
        match (object, data) {
            (true, false) => Ok(KeyProperty::Object(if inverse {
                ObjectPropertyExpression::inverse_of(iri)
            } else {
                ObjectPropertyExpression::named(iri)
            })),
            (false, true) => Ok(KeyProperty::Data(iri)),
            (true, true) => Err(ReadError::AmbiguousPropertyRole { offset }),
            (false, false) => Err(ReadError::UnresolvedPropertyRole { offset }),
        }
    }
}

pub(super) enum KeyProperty {
    Object(ObjectPropertyExpression),
    Data(Iri<String>),
}
