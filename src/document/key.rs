use iri_rfc3987::Iri;
use owl_structural_model::{
    Axiom, AxiomAnnotations, EntityKind, KeyProperties, ObjectPropertyExpression,
};
use tokio::io::AsyncRead;

use crate::{NameRole, ReportedName};

use super::{
    Deviation, DocumentEvent, FrameSubject, GrammarDeviation, Kind, ManchesterReader, ReadError,
    Token, frame_clause, ontology_body,
};

/// How the properties of a key are set apart. The grammar has blanks, the
/// OWL API writes commas; a key has the same everywhere.
enum Separator {
    /// Fewer than two properties were read.
    Undecided,
    Blank,
    Comma,
}

/// The properties of a key, as far as they were read.
struct KeyList {
    objects: Vec<ObjectPropertyExpression>,
    data: Vec<Iri<String>>,
    separator: Separator,
    /// The comma read last, until a property follows.
    open_comma: Option<usize>,
}

impl KeyList {
    const fn new() -> Self {
        Self {
            objects: Vec::new(),
            data: Vec::new(),
            separator: Separator::Undecided,
            open_comma: None,
        }
    }

    fn len(&self) -> usize {
        self.objects.len() + self.data.len()
    }

    fn comma(&mut self, offset: usize) -> Result<(), ReadError> {
        let expected = match self.separator {
            _ if self.len() == 0 || self.open_comma.is_some() => "key property expression",
            Separator::Blank => "no comma, as between the key properties before",
            Separator::Undecided | Separator::Comma => {
                self.separator = Separator::Comma;
                self.open_comma = Some(offset);
                return Ok(());
            }
        };
        Err(ReadError::Syntax { expected, offset })
    }

    /// A property starts at `offset`.
    fn start_property(&mut self, offset: usize) -> Result<(), ReadError> {
        if self.open_comma.take().is_some() || self.len() == 0 {
            return Ok(());
        }
        if matches!(self.separator, Separator::Comma) {
            return Err(ReadError::Syntax {
                expected: "comma, as between the key properties before",
                offset,
            });
        }
        self.separator = Separator::Blank;
        Ok(())
    }

    fn push(&mut self, property: KeyProperty) {
        match property {
            KeyProperty::Object(property) => self.objects.push(property),
            KeyProperty::Data(property) => self.data.push(property),
        }
    }

    /// The key whose keyword is at `offset`.
    fn finish(self, offset: usize) -> Result<KeyProperties, ReadError> {
        if let Some(offset) = self.open_comma {
            return Err(ReadError::Syntax {
                expected: "key property expression after the comma",
                offset,
            });
        }
        KeyProperties::try_new(self.objects, self.data).map_err(|_| ReadError::Syntax {
            expected: "at least one key property expression",
            offset,
        })
    }
}

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    pub(super) async fn has_key(
        &mut self,
        subject: FrameSubject,
        offset: usize,
    ) -> Result<DocumentEvent, ReadError> {
        if self.class_expressions.is_none() {
            return Err(ReadError::Unsupported {
                keyword: "HasKey:".to_owned(),
                offset,
            });
        }
        let limit = self.axiom_operand_limit.get();
        let mut keys = KeyList::new();
        let mut annotations = AxiomAnnotations::empty();
        let mut commas = None;
        while let Some(token) = self.lexer.next().await? {
            match &token.kind {
                Kind::Word(word)
                    if keys.len() == 0 && annotations.is_empty() && word == "Annotations:" =>
                {
                    annotations = self.operand_annotation_list().await?;
                    continue;
                }
                Kind::Word(word)
                    if ontology_body(word) || frame_clause(EntityKind::Class, word) =>
                {
                    self.lookahead = Some(token);
                    break;
                }
                Kind::Comma => {
                    keys.comma(token.offset)?;
                    if commas.is_none() {
                        let construct = GrammarDeviation::KeyCommas;
                        commas = Some(self.owl_api_form(construct, token.offset)?);
                    }
                    continue;
                }
                _ => {}
            }
            if keys.len() == limit {
                return Err(ReadError::AxiomOperandLimit { limit, offset });
            }
            keys.start_property(token.offset)?;
            keys.push(self.key_property(token).await?);
        }
        let properties = keys.finish(offset)?;
        if let Some(position) = commas {
            self.report(Deviation {
                construct: GrammarDeviation::KeyCommas,
                position,
                subject: subject.entity(),
            });
        }
        let class = self.class_subject(subject)?;
        Ok(DocumentEvent::Axiom(Box::new(
            Axiom::has_key(class, properties).with_annotations(annotations),
        )))
    }

    pub(super) async fn key_property(&mut self, token: Token) -> Result<KeyProperty, ReadError> {
        let (iri, inverse, offset) = self.property_iri(token).await?;
        if self.asks_outside() {
            Box::pin(self.ask_for_property(&iri, offset)).await?;
        }
        let object = self.has_role(&iri, NameRole::ObjectProperty);
        let data = !inverse && self.has_role(&iri, NameRole::DataProperty);
        match (object, data) {
            (true, false) => Ok(KeyProperty::Object(if inverse {
                ObjectPropertyExpression::inverse_of(iri)
            } else {
                ObjectPropertyExpression::named(iri)
            })),
            (false, true) => Ok(KeyProperty::Data(iri)),
            (true, true) => Err(ReadError::AmbiguousPropertyRole {
                property: Box::new(ReportedName::Iri(iri)),
                offset,
            }),
            (false, false) => Err(ReadError::UnresolvedPropertyRole {
                property: Box::new(ReportedName::Iri(iri)),
                offset,
            }),
        }
    }
}

pub(super) enum KeyProperty {
    Object(ObjectPropertyExpression),
    Data(Iri<String>),
}
