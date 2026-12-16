use iri_rfc3987::Iri;
use owl_structural_model::{
    Annotation, AnnotationValue, AxiomAnnotations, BlankNodeId, OwlLiteral,
};
use rdf_structural_model::LanguageTag;
use tokio::io::AsyncRead;

use super::{DocumentEvent, Kind, ManchesterReader, ReadError, Stage, Token};
use crate::{literal::numeric_literal, valid_local_name};

pub(super) enum IriOrLiteral {
    Iri(Iri<String>),
    Literal(OwlLiteral),
}

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    pub(super) async fn ontology_annotation(&mut self) -> Result<DocumentEvent, ReadError> {
        let (property, value) = self.annotation_item().await?;
        let boundary = self.lexer.next().await?;
        let next = self.list_continues(boundary, None)?;
        self.stage = Stage::OntologyAnnotations { next };
        Ok(DocumentEvent::OntologyAnnotation(Box::new(
            Annotation::new(property, value),
        )))
    }

    pub(super) async fn annotation_item(
        &mut self,
    ) -> Result<(Iri<String>, AnnotationValue), ReadError> {
        let property = self.required("annotation property IRI").await?;
        if matches!(&property.kind, Kind::Word(word) if word == "Annotations:") {
            return Err(ReadError::Unsupported {
                keyword: "nested Annotations:".to_owned(),
                offset: property.offset,
            });
        }
        let property = self.resolve_iri(property)?;
        let target = self.required("annotation value").await?;
        if let Kind::Word(word) = &target.kind
            && let Some(label) = word.strip_prefix("_:")
        {
            let offset = target.offset;
            let invalid_label = || ReadError::Syntax {
                expected: "anonymous individual label",
                offset,
            };
            if !valid_local_name(label) {
                return Err(invalid_label());
            }
            let scope = self
                .blank_scope
                .as_ref()
                .ok_or_else(|| ReadError::Unsupported {
                    keyword: "anonymous annotation value".to_owned(),
                    offset,
                })?;
            self.check_iri_limit(scope.as_str().len(), offset)?;
            let blank = BlankNodeId::try_new(scope.clone(), label.to_owned())
                .map_err(|_| invalid_label())?;
            return Ok((property, AnnotationValue::AnonymousIndividual(blank)));
        }
        let value = match self
            .iri_or_literal(target, "anonymous annotation value")
            .await?
        {
            IriOrLiteral::Iri(iri) => AnnotationValue::Iri(iri),
            IriOrLiteral::Literal(literal) => AnnotationValue::Literal(literal),
        };
        Ok((property, value))
    }

    pub(super) async fn leading_axiom_annotations(
        &mut self,
        token: Token,
        operand: &'static str,
    ) -> Result<(AxiomAnnotations, Token), ReadError> {
        if !matches!(&token.kind, Kind::Word(word) if word == "Annotations:") {
            return Ok((AxiomAnnotations::empty(), token));
        }
        let offset = token.offset;
        let limit = self.axiom_operand_limit.get();
        let mut annotations = Vec::new();
        loop {
            if annotations.len() == limit {
                return Err(ReadError::AxiomOperandLimit { limit, offset });
            }
            let (property, value) = self.annotation_item().await?;
            annotations.push(Annotation::new(property, value));
            let boundary = self.required(operand).await?;
            if !matches!(boundary.kind, Kind::Comma) {
                return Ok((AxiomAnnotations::new(annotations), boundary));
            }
        }
    }

    pub(super) async fn iri_or_literal(
        &mut self,
        token: Token,
        anonymous_keyword: &'static str,
    ) -> Result<IriOrLiteral, ReadError> {
        let offset = token.offset;
        let literal = match token.kind {
            Kind::Quoted(lexical) => self.quoted_literal(lexical).await?,
            Kind::Word(ref word) if let Some(literal) = numeric_literal(word) => literal,
            Kind::Word(ref word) if word.strip_prefix("_:").is_some_and(valid_local_name) => {
                return Err(ReadError::Unsupported {
                    keyword: anonymous_keyword.to_owned(),
                    offset,
                });
            }
            _ => return self.resolve_iri(token).map(IriOrLiteral::Iri),
        };
        self.check_iri_limit(literal.metadata().datatype().as_str().len(), offset)?;
        Ok(IriOrLiteral::Literal(literal))
    }

    async fn quoted_literal(&mut self, lexical: String) -> Result<OwlLiteral, ReadError> {
        let Some(suffix) = self.lexer.literal_suffix().await? else {
            return Ok(OwlLiteral::string(lexical));
        };
        match suffix.kind {
            Kind::DatatypeMarker => {
                let adjacent = self.lexer.offset();
                let token = self.required("literal datatype").await?;
                if token.offset != adjacent {
                    return Err(ReadError::Syntax {
                        expected: "datatype adjacent to ^^",
                        offset: adjacent,
                    });
                }
                let datatype = self.resolve_datatype(token)?;
                OwlLiteral::typed(lexical, datatype).map_err(|_| ReadError::Syntax {
                    expected: "datatype without language or direction facets",
                    offset: adjacent,
                })
            }
            Kind::Word(ref word) if let Some(tag) = word.strip_prefix('@') => {
                let language =
                    LanguageTag::try_new(tag.to_owned()).map_err(|_| ReadError::Syntax {
                        expected: "BCP 47 language tag",
                        offset: suffix.offset,
                    })?;
                Ok(OwlLiteral::language_tagged(lexical, language))
            }
            _ => Err(ReadError::Syntax {
                expected: "literal suffix",
                offset: suffix.offset,
            }),
        }
    }
}
