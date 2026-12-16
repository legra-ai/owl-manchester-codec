use owl_structural_model::{AxiomAnnotations, ClassExpression, EntityKind};
use tokio::io::AsyncRead;

use super::{
    ClassExpressions, Kind, ManchesterReader, ReadError, Token, frame_clause, ontology_body,
    resolve_document_name,
};
use crate::{Limits, Name, NameRole, parse_class_expression, parse_class_expression_with_scope};

/// One class operand with its own leading annotations and the token that
/// ended it.
pub(super) struct AnnotatedClass {
    pub(super) annotations: AxiomAnnotations,
    pub(super) class: ClassExpression,
    pub(super) boundary: Option<Token>,
}

/// One raw operand span captured for an embedded parser.
pub(super) struct CapturedOperand {
    pub(super) annotations: AxiomAnnotations,
    pub(super) operand: super::lexer::Operand,
    pub(super) limits: Limits,
}

const COMPLEX_START: [&str; 10] = [
    "and", "or", "that", "some", "only", "min", "max", "exactly", "value", "Self",
];

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    pub(super) async fn class_operand(
        &mut self,
        keyword: &'static str,
        frame: Option<EntityKind>,
    ) -> Result<AnnotatedClass, ReadError> {
        if self.class_expressions.is_some() {
            return self.complex_class_operand(frame).await;
        }
        let (annotations, token) = self.annotated_token("named class operand").await?;
        if matches!(&token.kind, Kind::OpenGroup | Kind::OpenEnumeration)
            || matches!(&token.kind, Kind::Word(word) if matches!(word.as_str(), "not" | "inverse"))
        {
            return Err(ReadError::Unsupported {
                keyword: keyword.to_owned(),
                offset: token.offset,
            });
        }
        let class = ClassExpression::named(self.resolve_iri(token)?);
        let boundary = self.lexer.next().await?;
        if let Some(Token {
            kind: Kind::Word(word),
            offset,
        }) = &boundary
            && COMPLEX_START.contains(&word.as_str())
        {
            // A named IRI at the start of a complex expression does not
            // constitute a complete operand.
            return Err(ReadError::Unsupported {
                keyword: keyword.to_owned(),
                offset: *offset,
            });
        }
        Ok(AnnotatedClass {
            annotations,
            class,
            boundary,
        })
    }

    async fn complex_class_operand(
        &mut self,
        frame: Option<EntityKind>,
    ) -> Result<AnnotatedClass, ReadError> {
        let CapturedOperand {
            annotations,
            operand,
            limits,
        } = self.capture_expression_operand(frame).await?;
        let ClassExpressions {
            resolve_property, ..
        } = self
            .class_expressions
            .as_mut()
            .expect("complex operands enabled");
        let mut resolve = |name: Name<'_>, role: NameRole| {
            let iri = resolve_document_name(&self.prefixes, name)?;
            if matches!(role, NameRole::ObjectProperty | NameRole::DataProperty)
                && !resolve_property(&iri, role)
            {
                return None;
            }
            Some(iri)
        };
        let class = if let Some(scope) = &self.blank_scope {
            parse_class_expression_with_scope(&operand.source, limits, scope, &mut resolve)
        } else {
            parse_class_expression(&operand.source, limits, &mut resolve)
        }
        .map_err(|error| ReadError::ClassExpression {
            offset: operand.offset,
            error,
        })?;
        Ok(AnnotatedClass {
            annotations,
            class,
            boundary: operand.boundary,
        })
    }

    /// Capture one operand source span, reading an optional leading
    /// `Annotations:` list first.
    pub(super) async fn capture_expression_operand(
        &mut self,
        frame: Option<EntityKind>,
    ) -> Result<CapturedOperand, ReadError> {
        let mut limits = self
            .class_expressions
            .as_ref()
            .expect("complex operands enabled")
            .limits;
        limits.iri_bytes = limits.iri_bytes.min(self.limits.token_bytes);
        let mut annotations = AxiomAnnotations::empty();
        let mut annotated = false;
        loop {
            let operand = self
                .lexer
                .class_operand(limits.input_bytes.get(), |word| {
                    ontology_body(word) || frame.is_some_and(|kind| frame_clause(kind, word))
                })
                .await?;
            let leading = matches!(
                &operand.boundary,
                Some(Token { kind: Kind::Word(word), .. }) if word == "Annotations:"
            );
            if annotated && !operand.has_operand {
                return Err(ReadError::Syntax {
                    expected: "annotated operand",
                    offset: operand.offset,
                });
            }
            if operand.has_operand || !leading {
                // An empty span reaches the embedded parser, which reports it.
                return Ok(CapturedOperand {
                    annotations,
                    operand,
                    limits,
                });
            }
            annotations = self.operand_annotation_list().await?;
            annotated = true;
        }
    }
}
