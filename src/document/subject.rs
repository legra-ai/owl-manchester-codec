//! Reading what a frame is about.

use owl_structural_model::{Axiom, AxiomAnnotations, Entity, EntityKind, Individual};
use rdf_structural_model::DocumentPosition;
use tokio::io::AsyncRead;

use super::frame::UnnamedSubject;
use super::lexer::WordForm;
use super::operand::COMPLEX_START;
use super::{
    Deviation, DocumentEvent, FrameSubject, GrammarDeviation, Kind, ManchesterReader, ReadError,
    Stage, Token,
};

/// Annotations that stand before the name of a frame, and where.
struct LeadingAnnotations {
    position: DocumentPosition,
    annotations: AxiomAnnotations,
}

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    /// Read the subject of a frame of `kind`, whose keyword was read last.
    /// Returns its declaration, if it has one.
    pub(super) async fn frame_start(
        &mut self,
        kind: EntityKind,
    ) -> Result<Option<DocumentEvent>, ReadError> {
        // The other frames do not make room for what is only read in the
        // forms of the OWL API.
        if kind == EntityKind::Class && self.on_deviation.is_some() {
            return Box::pin(self.class_frame()).await;
        }
        let Some(token) = self.lexer.next().await? else {
            return Err(self.no_subject());
        };
        if let Some(construct) = token.starts_form(kind) {
            return Box::pin(self.owl_api_frame(construct, kind, token)).await;
        }
        self.name_frame(kind, token)
    }

    #[cold]
    fn no_subject(&self) -> ReadError {
        ReadError::Syntax {
            expected: "frame subject",
            offset: self.lexer.offset(),
        }
    }

    /// Read the subject of a `Class:` frame, which can be an expression.
    async fn class_frame(&mut self) -> Result<Option<DocumentEvent>, ReadError> {
        let kind = EntityKind::Class;
        self.start_subject(kind);
        let token = self.required("frame subject").await?;
        if let Some(construct) = token.starts_form(kind) {
            return Box::pin(self.owl_api_frame(construct, kind, token)).await;
        }
        if let Some(next) = self.lexer.next().await? {
            if token.is_name() && next.is_complex() {
                Box::pin(self.class_expression_frame(vec![token, next])).await?;
                return Ok(None);
            }
            self.lookahead = Some(next);
        }
        self.lexer.end_operand();
        self.name_frame(kind, token)
    }

    /// Start a frame about the name or anonymous individual `token`.
    #[inline(always)]
    fn name_frame(
        &mut self,
        kind: EntityKind,
        token: Token,
    ) -> Result<Option<DocumentEvent>, ReadError> {
        let subject = self.named_subject(kind, token)?;
        let declaration = match &subject {
            FrameSubject::Named(named) => {
                let entity = Entity::new(named.kind, named.iri.clone());
                Some(DocumentEvent::Axiom(Box::new(Axiom::declaration(entity))))
            }
            _ => None,
        };
        self.start_frame(subject);
        Ok(declaration)
    }

    /// Read a frame whose subject starts with `token` in a form of the OWL
    /// API.
    async fn owl_api_frame(
        &mut self,
        construct: GrammarDeviation,
        kind: EntityKind,
        token: Token,
    ) -> Result<Option<DocumentEvent>, ReadError> {
        match construct {
            GrammarDeviation::InversePropertyFrame => {
                self.inverse_property_frame(token).await?;
                Ok(None)
            }
            GrammarDeviation::ClassExpressionFrame => {
                self.class_expression_frame(vec![token]).await?;
                Ok(None)
            }
            GrammarDeviation::AnnotationsBeforeName => {
                let leading = LeadingAnnotations {
                    position: self
                        .owl_api_form(GrammarDeviation::AnnotationsBeforeName, token.offset)?,
                    annotations: self.operand_annotation_list().await?,
                };
                self.start_subject(kind);
                let token = self.required("name after the annotations").await?;
                self.name_only(kind, &token).await?;
                self.annotated_frame(kind, token, leading)
            }
            GrammarDeviation::KeyCommas => unreachable!("a key is not a subject"),
        }
    }

    /// After annotations only a name can stand, no expression.
    async fn name_only(&mut self, kind: EntityKind, token: &Token) -> Result<(), ReadError> {
        let error = ReadError::Syntax {
            expected: "name after the annotations",
            offset: token.offset,
        };
        if token.starts_form(kind).is_some() {
            return Err(error);
        }
        if kind == EntityKind::Class
            && let Some(next) = self.lexer.next().await?
        {
            if token.is_name() && next.is_complex() {
                return Err(error);
            }
            self.lookahead = Some(next);
        }
        self.lexer.end_operand();
        Ok(())
    }

    /// The place of an expression after `Class:` is needed after more was
    /// read. Costs nothing unless such expressions are read.
    fn start_subject(&mut self, kind: EntityKind) {
        if kind == EntityKind::Class && self.on_deviation.is_some() {
            let limits = self
                .class_expressions
                .as_ref()
                .map(|enabled| enabled.limits);
            let limit = limits.map_or(self.limits.token_bytes, |limits| limits.input_bytes);
            self.lexer.start_operand(limit.get());
        }
    }

    #[inline(always)]
    fn named_subject(&mut self, kind: EntityKind, token: Token) -> Result<FrameSubject, ReadError> {
        Ok(match kind {
            EntityKind::NamedIndividual => match self.resolve_individual(token, "Individual:")? {
                Individual::Named(iri) => FrameSubject::named(kind, iri),
                Individual::Anonymous(blank) => FrameSubject::Anonymous(blank),
            },
            EntityKind::Datatype => FrameSubject::named(kind, self.resolve_datatype(token)?),
            _ => FrameSubject::named(kind, self.resolve_iri(token)?),
        })
    }

    fn annotated_frame(
        &mut self,
        kind: EntityKind,
        token: Token,
        leading: LeadingAnnotations,
    ) -> Result<Option<DocumentEvent>, ReadError> {
        let offset = token.offset;
        let subject = self.named_subject(kind, token)?;
        // Nothing declares an anonymous individual.
        let Some(entity) = subject.entity() else {
            return Err(ReadError::Syntax {
                expected: "name after the annotations",
                offset,
            });
        };
        self.start_frame(subject);
        self.report(Deviation {
            construct: GrammarDeviation::AnnotationsBeforeName,
            position: leading.position,
            subject: Some(entity.clone()),
        });
        let declaration = Axiom::declaration(entity).with_annotations(leading.annotations);
        Ok(Some(DocumentEvent::Axiom(Box::new(declaration))))
    }

    #[inline]
    fn start_frame(&mut self, subject: FrameSubject) {
        self.stage = Stage::Frame {
            subject,
            next: None,
            datatype_defined: false,
        };
    }

    async fn inverse_property_frame(&mut self, inverse: Token) -> Result<(), ReadError> {
        let construct = GrammarDeviation::InversePropertyFrame;
        let position = self.owl_api_form(construct, inverse.offset)?;
        let (property, _, _) = self.property_iri(inverse).await?;
        self.start_frame(FrameSubject::Unnamed(Box::new(UnnamedSubject::Inverse(
            property,
        ))));
        self.report(Deviation {
            construct,
            position,
            subject: None,
        });
        Ok(())
    }

    /// Read the rest of an expression after `Class:` that begins with
    /// `start`.
    async fn class_expression_frame(&mut self, start: Vec<Token>) -> Result<(), ReadError> {
        let construct = GrammarDeviation::ClassExpressionFrame;
        let kind = Some(EntityKind::Class);
        let offset = start[0].offset;
        let position = self.owl_api_form(construct, offset)?;
        let Some(limits) = self.operand_limits() else {
            return Err(ReadError::Unsupported {
                keyword: "class expression after Class:".to_owned(),
                offset,
            });
        };
        // Nothing of an earlier frame is held any more.
        self.event_budget.start_event();
        let first = self.lexer.keep(&start);
        let operand = self
            .lexer
            .class_operand(first, limits.input_bytes.get(), Self::ends_operand(kind))
            .await?;
        if self.asks_outside() {
            Box::pin(self.ask_for_operand(&operand)).await?;
        }
        let class = self.parse_class_operand(&operand, limits)?;
        let bytes = self.event_budget.used();
        let end = operand.boundary.as_ref().map(|token| token.offset);
        if self.list_continues(operand.boundary, kind)? {
            return Err(ReadError::Syntax {
                expected: "one class expression after Class:",
                offset: end.expect("a list continuation has a comma"),
            });
        }
        self.start_frame(FrameSubject::Unnamed(Box::new(
            UnnamedSubject::Expression { class, bytes },
        )));
        self.report(Deviation {
            construct,
            position,
            subject: None,
        });
        Ok(())
    }
}

impl Token {
    /// The form of the OWL API that a subject after the keyword of `kind` has
    /// if it starts with this token.
    #[inline]
    pub(super) fn starts_form(&self, kind: EntityKind) -> Option<GrammarDeviation> {
        let expression = match &self.kind {
            Kind::Word(word) => match word.as_str() {
                "Annotations:" => return Some(GrammarDeviation::AnnotationsBeforeName),
                "inverse" if kind == EntityKind::ObjectProperty => {
                    return Some(GrammarDeviation::InversePropertyFrame);
                }
                "not" | "inverse" => true,
                _ => false,
            },
            Kind::OpenGroup | Kind::OpenEnumeration => true,
            _ => false,
        };
        (expression && kind == EntityKind::Class).then_some(GrammarDeviation::ClassExpressionFrame)
    }

    pub(super) fn is_name(&self) -> bool {
        match &self.kind {
            Kind::FullIri(_) => true,
            Kind::Word(word) => word.form() != WordForm::Blank,
            _ => false,
        }
    }

    pub(super) fn is_blank(&self) -> bool {
        matches!(&self.kind, Kind::Word(word) if word.form() == WordForm::Blank)
    }

    /// Whether a name before this token starts a class expression.
    pub(super) fn is_complex(&self) -> bool {
        matches!(&self.kind, Kind::Word(word) if COMPLEX_START.contains(&word.as_str()))
    }
}
