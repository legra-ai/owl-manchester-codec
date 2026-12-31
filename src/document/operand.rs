use owl_structural_model::{AxiomAnnotations, ClassExpression, EntityKind};
use tokio::io::AsyncRead;

use super::{
    ClassExpressions, Kind, ManchesterReader, ReadError, Token, frame_clause,
    keyword::UnreadConstruct, lexer::Operand, ontology_body, resolve_document_name,
};
use crate::{Limits, Name, NameRole, parse_class_tokens};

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
    pub(super) operand: Operand,
    pub(super) limits: Limits,
}

/// What follows a name that starts a class expression.
pub(super) const COMPLEX_START: [&str; 10] = [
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
        if self.asks_outside() {
            Box::pin(self.ask_for_operand(&operand)).await?;
        }
        let class = self.parse_class_operand(&operand, limits)?;
        Ok(AnnotatedClass {
            annotations,
            class,
            boundary: operand.boundary,
        })
    }

    /// Parse the operand whose tokens the lexer holds.
    #[inline(always)]
    pub(super) fn parse_class_operand(
        &mut self,
        operand: &Operand,
        limits: Limits,
    ) -> Result<ClassExpression, ReadError> {
        let ClassExpressions {
            resolve_property, ..
        } = self
            .class_expressions
            .as_mut()
            .expect("complex operands enabled");
        let outside = self.outside.as_deref();
        let mut resolve = |name: Name<'_>, role: NameRole| {
            let iri = resolve_document_name(&self.prefixes, name)?;
            if matches!(role, NameRole::ObjectProperty | NameRole::DataProperty)
                && !resolve_property(&iri, role)
                && !outside.is_some_and(|outside| outside.confirms(&iri, role))
            {
                return None;
            }
            Some(iri)
        };
        let class = parse_class_tokens(
            &self.lexer.operand,
            operand.span,
            limits,
            self.blank_scope.as_ref(),
            &mut resolve,
            &mut self.event_budget,
        )
        .map_err(|error| {
            let error = error
                .with_full_name(|name| resolve_document_name(&self.prefixes, Name::Short(name)));
            ReadError::class_operand(operand.offset, error)
        })?;
        self.report_facet_numbers(operand);
        Ok(class)
    }

    /// The limits of a complex operand, if such operands are read.
    pub(super) fn operand_limits(&self) -> Option<Limits> {
        let mut limits = self.class_expressions.as_ref()?.limits;
        limits.iri_bytes = limits.iri_bytes.min(self.limits.token_bytes);
        Some(limits)
    }

    /// Whether a keyword ends an operand in a frame of the kind `frame`.
    pub(super) fn ends_operand(frame: Option<EntityKind>) -> impl Fn(&str) -> bool {
        move |word| {
            ontology_body(word)
                || frame.is_some_and(|kind| frame_clause(kind, word))
                || word == "Prefix:"
                || word
                    .strip_suffix(':')
                    .and_then(UnreadConstruct::of)
                    .is_some()
        }
    }

    /// Capture one operand source span, reading an optional leading
    /// `Annotations:` list first.
    pub(super) async fn capture_expression_operand(
        &mut self,
        frame: Option<EntityKind>,
    ) -> Result<CapturedOperand, ReadError> {
        let limits = self.operand_limits().expect("complex operands enabled");
        let mut annotations = AxiomAnnotations::empty();
        let mut annotated = false;
        loop {
            let first = self.lexer.start_operand(limits.input_bytes.get());
            let operand = self
                .lexer
                .class_operand(first, limits.input_bytes.get(), Self::ends_operand(frame))
                .await?;
            let leading = matches!(
                &operand.boundary,
                Some(Token { kind: Kind::Word(word), .. }) if word == "Annotations:"
            );
            if !operand.has_operand
                && !leading
                && let Some(error) = operand
                    .boundary
                    .as_ref()
                    .and_then(|token| self.unread_token(token))
            {
                return Err(error);
            }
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
