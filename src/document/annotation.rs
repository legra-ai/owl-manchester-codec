use iri_rfc3987::Iri;
use owl_structural_model::{Annotation, AnnotationValue, AxiomAnnotations, Individual, OwlLiteral};
use rdf_structural_model::{LanguageTag, RDF_PLAIN_LITERAL};
use tokio::io::AsyncRead;

use super::{DocumentEvent, Kind, ManchesterReader, ReadError, Stage, Token};
use crate::literal::{BooleanLiteral, NumberLiteral};

pub(super) struct ParsedAnnotation {
    pub(super) property: Iri<String>,
    pub(super) value: AnnotationValue,
    pub(super) annotations: AxiomAnnotations,
}

impl ParsedAnnotation {
    fn into_annotation(self) -> Annotation {
        Annotation::new(self.property, self.value).with_annotations(self.annotations)
    }
}

pub(super) enum IndividualOrLiteral {
    Individual(Individual),
    Literal(OwlLiteral),
}

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    pub(super) async fn ontology_annotation(&mut self) -> Result<DocumentEvent, ReadError> {
        let annotation = self.annotation_item(&mut 0).await?;
        let boundary = self.lexer.next().await?;
        let next = self.list_continues(boundary, None)?;
        self.stage = Stage::OntologyAnnotations { next };
        Ok(DocumentEvent::OntologyAnnotation(Box::new(
            annotation.into_annotation(),
        )))
    }

    pub(super) async fn annotation_item(
        &mut self,
        nodes: &mut usize,
    ) -> Result<ParsedAnnotation, ReadError> {
        let mut property = self.reserve_annotation_property(nodes).await?;
        // bounded: `annotation_depth` lists, together `axiom_operand_limit`.
        let mut frames: Vec<Vec<Annotation>> = Vec::new();
        'item: loop {
            while matches!(&property.kind, Kind::Word(word) if word == "Annotations:") {
                let limit = self.annotation_depth;
                if frames.len() + 1 == limit {
                    return Err(ReadError::AnnotationDepthLimit {
                        limit,
                        offset: property.offset,
                    });
                }
                frames.push(Vec::new());
                property = self.reserve_annotation_property(nodes).await?;
            }
            let mut annotation = self.annotation_payload(property, Vec::new()).await?;
            while let Some(children) = frames.last_mut() {
                children.push(annotation.into_annotation());
                let boundary = self
                    .required("comma or enclosing annotation property IRI")
                    .await?;
                if matches!(boundary.kind, Kind::Comma) {
                    property = self.reserve_annotation_property(nodes).await?;
                    continue 'item;
                }
                // A non-comma token ends the inner list and starts its enclosing annotation.
                let children = frames.pop().expect("the annotation list has a frame");
                annotation = self.annotation_payload(boundary, children).await?;
            }
            return Ok(annotation);
        }
    }

    async fn reserve_annotation_property(&mut self, nodes: &mut usize) -> Result<Token, ReadError> {
        let limit = self.axiom_operand_limit.get();
        if *nodes == limit {
            return Err(ReadError::AxiomOperandLimit {
                limit,
                offset: self.lexer.offset(),
            });
        }
        *nodes += 1;
        self.required("annotation property IRI").await
    }

    async fn annotation_payload(
        &mut self,
        property: Token,
        annotations: Vec<Annotation>,
    ) -> Result<ParsedAnnotation, ReadError> {
        let property = self.resolve_iri(property)?;
        let target = self.required("annotation value").await?;
        let value = match self
            .individual_or_literal(target, "anonymous annotation value")
            .await?
        {
            IndividualOrLiteral::Individual(Individual::Named(iri)) => AnnotationValue::Iri(iri),
            IndividualOrLiteral::Individual(Individual::Anonymous(blank)) => {
                AnnotationValue::AnonymousIndividual(blank)
            }
            IndividualOrLiteral::Literal(literal) => AnnotationValue::Literal(literal),
        };
        Ok(ParsedAnnotation {
            property,
            value,
            annotations: AxiomAnnotations::new(annotations),
        })
    }

    pub(super) async fn leading_axiom_annotations(
        &mut self,
        token: Token,
        operand: &'static str,
    ) -> Result<(AxiomAnnotations, Token), ReadError> {
        if !matches!(&token.kind, Kind::Word(word) if word == "Annotations:") {
            return Ok((AxiomAnnotations::empty(), token));
        }
        let annotations = self.operand_annotation_list().await?;
        Ok((annotations, self.required(operand).await?))
    }

    /// Read one required token with its optional leading `Annotations:` list.
    pub(super) async fn annotated_token(
        &mut self,
        expected: &'static str,
    ) -> Result<(AxiomAnnotations, Token), ReadError> {
        let token = self.required(expected).await?;
        self.leading_axiom_annotations(token, expected).await
    }

    /// Read the annotation list after a consumed `Annotations:` keyword up to,
    /// but excluding, the annotated operand.
    pub(super) async fn operand_annotation_list(&mut self) -> Result<AxiomAnnotations, ReadError> {
        let mut nodes = 0;
        let mut annotations = Vec::new();
        loop {
            annotations.push(self.annotation_item(&mut nodes).await?.into_annotation());
            if !self.lexer.skip_comma().await? {
                return Ok(AxiomAnnotations::new(annotations));
            }
        }
    }

    pub(super) async fn individual_or_literal(
        &mut self,
        token: Token,
        anonymous_keyword: &'static str,
    ) -> Result<IndividualOrLiteral, ReadError> {
        let offset = token.offset;
        if let Kind::Quoted(lexical) | Kind::Number(lexical, _) = &token.kind {
            self.charge(lexical.len(), offset)?;
        }
        let literal = match token.kind {
            Kind::Quoted(lexical) => self.quoted_literal(lexical).await?,
            Kind::Number(ref lexical, kind) => NumberLiteral::new(lexical, kind).literal(),
            Kind::Word(ref word) if let Some(boolean) = BooleanLiteral::of(word) => {
                self.charge(boolean.lexical().len(), offset)?;
                boolean.literal()
            }
            _ => {
                return self
                    .resolve_individual(token, anonymous_keyword)
                    .map(IndividualOrLiteral::Individual);
            }
        };
        self.check_iri_limit(literal.metadata().datatype().as_str().len(), offset)?;
        Ok(IndividualOrLiteral::Literal(literal))
    }

    async fn quoted_literal(&mut self, lexical: String) -> Result<OwlLiteral, ReadError> {
        let Some(suffix) = self.lexer.literal_suffix().await? else {
            return Ok(OwlLiteral::string(lexical));
        };
        match suffix.kind {
            Kind::DatatypeMarker => {
                let adjacent = self.lexer.offset();
                if self.lexer.at_blank().await? {
                    return Err(ReadError::Syntax {
                        expected: "datatype adjacent to ^^",
                        offset: adjacent,
                    });
                }
                let token = self.required("literal datatype").await?;
                let datatype = self.resolve_datatype(token)?;
                if datatype.as_str() == RDF_PLAIN_LITERAL {
                    return Ok(OwlLiteral::from_plain_literal(lexical));
                }
                OwlLiteral::typed(lexical, datatype).map_err(|_| ReadError::Syntax {
                    expected: "datatype without language or direction facets",
                    offset: adjacent,
                })
            }
            Kind::Language(tag) => {
                let language = LanguageTag::try_new(tag).map_err(|_| ReadError::Syntax {
                    expected: "BCP 47 language tag",
                    offset: suffix.offset,
                })?;
                let literal = OwlLiteral::language_tagged(lexical, language);
                let datatype = literal.metadata().datatype().as_str();
                self.check_iri_limit(datatype.len(), suffix.offset)?;
                Ok(literal)
            }
            _ => Err(ReadError::Syntax {
                expected: "literal suffix",
                offset: suffix.offset,
            }),
        }
    }
}
