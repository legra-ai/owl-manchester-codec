use owl_structural_model::{Annotation, AnnotationValue, OwlLiteral};
use rdf_structural_model::LanguageTag;
use tokio::io::AsyncRead;

use super::{DocumentEvent, Kind, ManchesterReader, ReadError, Stage, Token, ontology_body};
use crate::{literal::numeric_literal, valid_local_name};

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    pub(super) async fn ontology_annotation(&mut self) -> Result<DocumentEvent, ReadError> {
        let property = self.required("annotation property IRI").await?;
        if matches!(&property.kind, Kind::Word(word) if word == "Annotations:") {
            return Err(ReadError::Unsupported {
                keyword: "nested Annotations:".to_owned(),
                offset: property.offset,
            });
        }
        let property = self.resolve_iri(property)?;
        let target = self.required("annotation value").await?;
        let value = self.annotation_value(target).await?;
        let next = match self.lexer.next().await? {
            None => false,
            Some(Token {
                kind: Kind::Comma, ..
            }) => true,
            Some(Token {
                kind: Kind::Word(word),
                offset,
            }) if ontology_body(&word) => {
                self.lookahead = Some(Token {
                    kind: Kind::Word(word),
                    offset,
                });
                false
            }
            Some(token) => {
                return Err(ReadError::Syntax {
                    expected: "comma, Annotations:, ontology frame, or end of document",
                    offset: token.offset,
                });
            }
        };
        self.stage = Stage::OntologyAnnotations { next };
        Ok(DocumentEvent::OntologyAnnotation(Box::new(
            Annotation::new(property, value),
        )))
    }

    async fn annotation_value(&mut self, token: Token) -> Result<AnnotationValue, ReadError> {
        let offset = token.offset;
        let literal = match token.kind {
            Kind::Quoted(lexical) => self.quoted_literal(lexical).await?,
            Kind::Word(ref word) if let Some(literal) = numeric_literal(word) => literal,
            Kind::Word(ref word) if word.strip_prefix("_:").is_some_and(valid_local_name) => {
                return Err(ReadError::Unsupported {
                    keyword: "anonymous annotation value".to_owned(),
                    offset,
                });
            }
            _ => return self.resolve_iri(token).map(AnnotationValue::Iri),
        };
        self.check_iri_limit(literal.metadata().datatype().as_str().len(), offset)?;
        Ok(AnnotationValue::Literal(literal))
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
