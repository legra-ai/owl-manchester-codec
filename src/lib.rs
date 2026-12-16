//! Bounded OWL 2 Manchester editor codecs and an async document reader.

use std::{fmt, num::NonZeroUsize};

use iri_rfc3987::Iri;
use owl_structural_model::{
    BlankNodeId, BuiltInEntity, Cardinality, ClassExpression, DataRange, Individual,
    ObjectPropertyExpression, OperandList, StructuralModelError,
};
use rdf_winnow::pn::{is_pn_chars, is_pn_chars_base, is_pn_chars_u};

mod data_range;
pub use data_range::parse_data_range;
mod document;
pub use document::{DocumentEvent, DocumentLimits, ManchesterReader, ReadError};
mod literal;
mod render;
pub use render::{
    RenderError, RenderLimits, render_class_expression, render_data_range, render_individual_fact,
};
mod writer;
pub use writer::{AsyncManchesterWriter, ManchesterWriter, WriteError};

const MAX_DEPTH: usize = 32;

/// Input, resolution, and recursion bounds for one editor expression.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub input_bytes: NonZeroUsize,
    pub iri_bytes: NonZeroUsize,
    /// Maximum nested groups, complement operators, and restriction fillers.
    /// The implementation accepts limits between 0 and 32.
    pub depth: usize,
}

/// A lexically valid name in the input.
#[derive(Debug)]
pub enum Name<'a> {
    /// An absolute IRI written explicitly or expanded from a fixed prefix.
    Full(Iri<&'a str>),
    /// An abbreviated or bare name. Bare names use the caller's default prefix.
    Short(&'a str),
}

/// The OWL entity kind required at the use site.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NameRole {
    Class,
    ObjectProperty,
    DataProperty,
    NamedIndividual,
    Datatype,
}

/// Parse failures carry source byte offsets where applicable.
#[derive(Debug)]
pub enum ParseError {
    InputLimit {
        limit: usize,
    },
    IriLimit {
        limit: usize,
        offset: usize,
    },
    InvalidDepth,
    DepthLimit {
        limit: usize,
        offset: usize,
    },
    Syntax {
        expected: &'static str,
        offset: usize,
    },
    Unsupported {
        offset: usize,
    },
    Unresolved {
        role: NameRole,
        offset: usize,
    },
    AmbiguousProperty {
        offset: usize,
    },
    UnresolvedProperty {
        offset: usize,
    },
    ResolutionMismatch {
        offset: usize,
    },
    Structure(StructuralModelError),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InputLimit { limit } => write!(f, "expression exceeds {limit} bytes"),
            Self::IriLimit { limit, offset } => {
                write!(f, "IRI at byte {offset} exceeds {limit} bytes")
            }
            Self::InvalidDepth => f.write_str("nesting limit must be at most 32"),
            Self::DepthLimit { limit, offset } => write!(
                f,
                "expression exceeds nesting limit {limit} at byte {offset}"
            ),
            Self::Syntax { expected, offset } => write!(f, "expected {expected} at byte {offset}"),
            Self::Unsupported { offset } => {
                write!(f, "unsupported Manchester construct at byte {offset}")
            }
            Self::Unresolved { role, offset } => {
                write!(f, "unresolved {role:?} name at byte {offset}")
            }
            Self::AmbiguousProperty { offset } => {
                write!(
                    f,
                    "both object and data property roles confirmed at byte {offset}"
                )
            }
            Self::UnresolvedProperty { offset } => {
                write!(f, "unresolved object or data property at byte {offset}")
            }
            Self::ResolutionMismatch { offset } => {
                write!(f, "resolver changed a fixed IRI at byte {offset}")
            }
            Self::Structure(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ParseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Structure(error) => Some(error),
            _ => None,
        }
    }
}

/// Parse one complete Manchester class expression against the caller's name
/// context. The resolver must confirm the requested role, including for
/// full IRIs. Returning `None` refuses unresolved or wrongly typed names.
/// For restriction operators shared by object and data properties, the
/// resolver must confirm exactly one property role before the filler is read.
///
/// This editor entry point operates on a caller-owned UTF-8 field.
pub fn parse_class_expression(
    input: &str,
    limits: Limits,
    resolve: impl FnMut(Name<'_>, NameRole) -> Option<Iri<String>>,
) -> Result<ClassExpression, ParseError> {
    parse_expression(input, limits, None, resolve)
}

/// Parse an editor field using a document scope for anonymous individuals.
///
/// Use the same scope for all fields from one document and distinct scopes
/// across independent documents. Anonymous labels bypass the named entity
/// resolver. The supplied scope is subject to the IRI byte limit whenever
/// an anonymous operand is used.
pub fn parse_class_expression_with_scope(
    input: &str,
    limits: Limits,
    blank_scope: &Iri<String>,
    resolve: impl FnMut(Name<'_>, NameRole) -> Option<Iri<String>>,
) -> Result<ClassExpression, ParseError> {
    parse_expression(input, limits, Some(blank_scope), resolve)
}

fn parse_expression(
    input: &str,
    limits: Limits,
    blank_scope: Option<&Iri<String>>,
    resolve: impl FnMut(Name<'_>, NameRole) -> Option<Iri<String>>,
) -> Result<ClassExpression, ParseError> {
    let mut parser = Parser::new(input, limits, blank_scope, resolve)?;
    let expression = parser.disjunction(0)?;
    parser.require_end("end of expression")?;
    Ok(expression)
}

struct Parser<'a, F> {
    input: &'a str,
    cursor: usize,
    limits: Limits,
    blank_scope: Option<&'a Iri<String>>,
    resolve: F,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind<'a> {
    Open,
    Close,
    OpenEnumeration,
    CloseEnumeration,
    Comma,
    Full(&'a str),
    Word(&'a str),
    End,
}

#[derive(Clone, Copy)]
struct Token<'a> {
    kind: Kind<'a>,
    offset: usize,
    end: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PrimaryForm {
    Any,
    Restriction,
}

#[derive(Clone, Copy)]
enum Restriction {
    Some,
    Only,
    Min,
    Max,
    Exactly,
    HasSelf,
    HasValue,
}

impl<'a, F: FnMut(Name<'_>, NameRole) -> Option<Iri<String>>> Parser<'a, F> {
    fn new(
        input: &'a str,
        limits: Limits,
        blank_scope: Option<&'a Iri<String>>,
        resolve: F,
    ) -> Result<Self, ParseError> {
        if input.len() > limits.input_bytes.get() {
            return Err(ParseError::InputLimit {
                limit: limits.input_bytes.get(),
            });
        }
        if limits.depth > MAX_DEPTH {
            return Err(ParseError::InvalidDepth);
        }
        Ok(Self {
            input,
            cursor: 0,
            limits,
            blank_scope,
            resolve,
        })
    }

    fn require_end(&self, expected: &'static str) -> Result<(), ParseError> {
        let trailing = self.peek()?;
        if trailing.kind != Kind::End {
            return Err(ParseError::Syntax {
                expected,
                offset: trailing.offset,
            });
        }
        Ok(())
    }

    fn disjunction(&mut self, depth: usize) -> Result<ClassExpression, ParseError> {
        let first = self.conjunction(depth)?;
        if !self.word("or")? {
            return Ok(first);
        }
        let mut operands = vec![first];
        loop {
            operands.push(self.conjunction(depth)?);
            if !self.word("or")? {
                return ClassExpression::object_union_of(operands).map_err(ParseError::Structure);
            }
        }
    }

    fn conjunction(&mut self, depth: usize) -> Result<ClassExpression, ParseError> {
        let start = self.cursor;
        let head = self.take()?;
        let that = matches!(head.kind, Kind::Full(_) | Kind::Word(_)) && self.word("that")?;
        let (first, form) = if that {
            let class = self.resolve(head, NameRole::Class)?;
            (ClassExpression::named(class), PrimaryForm::Restriction)
        } else {
            self.cursor = start;
            let primary = self.primary(depth, PrimaryForm::Any)?;
            if !self.word("and")? {
                return Ok(primary);
            }
            (primary, PrimaryForm::Any)
        };
        let mut operands = vec![first];
        loop {
            operands.push(self.primary(depth, form)?);
            if !self.word("and")? {
                return ClassExpression::object_intersection_of(operands)
                    .map_err(ParseError::Structure);
            }
        }
    }

    fn primary(&mut self, depth: usize, form: PrimaryForm) -> Result<ClassExpression, ParseError> {
        let start = self.peek()?.offset;
        let negated = self.word("not")?;
        let depth = if negated {
            self.descend(depth, start)?
        } else {
            depth
        };
        let first = self.take()?;
        let expression = match first.kind {
            Kind::Open if form == PrimaryForm::Any => {
                let expression = self.disjunction(self.descend(depth, first.offset)?)?;
                let close = self.take()?;
                if close.kind != Kind::Close {
                    return Err(ParseError::Syntax {
                        expected: "closing parenthesis",
                        offset: close.offset,
                    });
                }
                expression
            }
            Kind::OpenEnumeration if form == PrimaryForm::Any => self.enumeration()?,
            Kind::Word("inverse") => {
                let property = self.take()?;
                self.restriction(property, depth, true, PrimaryForm::Restriction)?
            }
            Kind::Full(_) | Kind::Word(_) => self.restriction(first, depth, false, form)?,
            _ => {
                return Err(ParseError::Syntax {
                    expected: match form {
                        PrimaryForm::Any => "class or restriction",
                        PrimaryForm::Restriction => "restriction",
                    },
                    offset: first.offset,
                });
            }
        };
        Ok(if negated {
            ClassExpression::object_complement_of(expression)
        } else {
            expression
        })
    }

    fn restriction(
        &mut self,
        property: Token<'a>,
        depth: usize,
        inverse: bool,
        form: PrimaryForm,
    ) -> Result<ClassExpression, ParseError> {
        let operator = self.peek()?;
        let restriction = match operator.kind {
            Kind::Word("some") => Restriction::Some,
            Kind::Word("only") => Restriction::Only,
            Kind::Word("min") => Restriction::Min,
            Kind::Word("max") => Restriction::Max,
            Kind::Word("exactly") => Restriction::Exactly,
            Kind::Word("Self") => Restriction::HasSelf,
            Kind::Word("value") => Restriction::HasValue,
            Kind::Word("that") => {
                return Err(ParseError::Unsupported {
                    offset: operator.offset,
                });
            }
            _ if form == PrimaryForm::Any => {
                return Ok(ClassExpression::named(
                    self.resolve(property, NameRole::Class)?,
                ));
            }
            _ => {
                return Err(ParseError::Syntax {
                    expected: "restriction operator",
                    offset: operator.offset,
                });
            }
        };
        self.cursor = operator.end;
        if inverse || matches!(restriction, Restriction::HasSelf) {
            let iri = self.resolve(property, NameRole::ObjectProperty)?;
            let property = if inverse {
                ObjectPropertyExpression::inverse_of(iri)
            } else {
                ObjectPropertyExpression::named(iri)
            };
            return self.object_restriction(restriction, property, depth, operator.offset);
        }

        let object = self.property_role(property, NameRole::ObjectProperty)?;
        let data = self.property_role(property, NameRole::DataProperty)?;
        match (object, data) {
            (Some(iri), None) => self.object_restriction(
                restriction,
                ObjectPropertyExpression::named(iri),
                depth,
                operator.offset,
            ),
            (None, Some(iri)) => self.data_restriction(restriction, iri, depth, operator.offset),
            (Some(_), Some(_)) => Err(ParseError::AmbiguousProperty {
                offset: property.offset,
            }),
            (None, None) => Err(ParseError::UnresolvedProperty {
                offset: property.offset,
            }),
        }
    }

    fn property_role(
        &mut self,
        property: Token<'a>,
        role: NameRole,
    ) -> Result<Option<Iri<String>>, ParseError> {
        match self.resolve(property, role) {
            Ok(iri) => Ok(Some(iri)),
            Err(ParseError::Unresolved { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn object_restriction(
        &mut self,
        restriction: Restriction,
        property: ObjectPropertyExpression,
        depth: usize,
        offset: usize,
    ) -> Result<ClassExpression, ParseError> {
        use ClassExpression as Expr;
        match restriction {
            Restriction::Some | Restriction::Only => {
                let filler = self.primary(self.descend(depth, offset)?, PrimaryForm::Any)?;
                Ok(match restriction {
                    Restriction::Some => Expr::object_some_values_from(property, filler),
                    _ => Expr::object_all_values_from(property, filler),
                })
            }
            Restriction::Min | Restriction::Max | Restriction::Exactly => {
                let cardinality = self.cardinality()?;
                let filler = self
                    .cardinality_filler_depth(depth)?
                    .map(|inner| self.primary(inner, PrimaryForm::Any))
                    .transpose()?;
                Ok(match restriction {
                    Restriction::Min => Expr::object_min_cardinality(cardinality, property, filler),
                    Restriction::Max => Expr::object_max_cardinality(cardinality, property, filler),
                    _ => Expr::object_exact_cardinality(cardinality, property, filler),
                })
            }
            Restriction::HasSelf => Ok(Expr::object_has_self(property)),
            Restriction::HasValue => Ok(Expr::object_has_value(property, self.individual()?)),
        }
    }

    fn data_restriction(
        &mut self,
        restriction: Restriction,
        property: Iri<String>,
        depth: usize,
        offset: usize,
    ) -> Result<ClassExpression, ParseError> {
        use ClassExpression as Expr;
        match restriction {
            Restriction::Some | Restriction::Only => {
                let range = self.data_primary(self.descend(depth, offset)?)?;
                let properties =
                    OperandList::try_new(vec![property]).map_err(ParseError::Structure)?;
                Ok(match restriction {
                    Restriction::Some => Expr::DataSomeValuesFrom { properties, range },
                    _ => Expr::DataAllValuesFrom { properties, range },
                })
            }
            Restriction::Min | Restriction::Max | Restriction::Exactly => {
                let cardinality = self.cardinality()?;
                let range = if let Some(inner) = self.cardinality_filler_depth(depth)? {
                    self.data_primary(inner)?
                } else {
                    DataRange::datatype(
                        Iri::parse(BuiltInEntity::Literal.as_str())
                            .expect("built-in rdfs:Literal IRI is valid")
                            .into(),
                    )
                };
                Ok(match restriction {
                    Restriction::Min => Expr::DataMinCardinality {
                        cardinality,
                        property,
                        range,
                    },
                    Restriction::Max => Expr::DataMaxCardinality {
                        cardinality,
                        property,
                        range,
                    },
                    _ => Expr::DataExactCardinality {
                        cardinality,
                        property,
                        range,
                    },
                })
            }
            Restriction::HasValue => Ok(Expr::DataHasValue {
                property,
                value: self.literal()?,
            }),
            Restriction::HasSelf => Err(ParseError::Syntax {
                expected: "data property restriction operator",
                offset,
            }),
        }
    }

    fn cardinality_filler_depth(&self, depth: usize) -> Result<Option<usize>, ParseError> {
        let next = self.peek()?;
        match next.kind {
            Kind::End | Kind::Close | Kind::Word("and" | "or") => Ok(None),
            _ => self.descend(depth, next.offset).map(Some),
        }
    }

    fn enumeration(&mut self) -> Result<ClassExpression, ParseError> {
        let mut individuals = Vec::new();
        loop {
            individuals.push(self.individual()?);
            let next = self.take()?;
            match next.kind {
                Kind::Comma => {}
                Kind::CloseEnumeration => {
                    return ClassExpression::object_one_of(individuals)
                        .map_err(ParseError::Structure);
                }
                _ => {
                    return Err(ParseError::Syntax {
                        expected: "comma or closing brace",
                        offset: next.offset,
                    });
                }
            }
        }
    }

    fn individual(&mut self) -> Result<Individual, ParseError> {
        let token = self.take()?;
        match token.kind {
            Kind::Word(name) if name.starts_with("_:") => {
                let scope = self.blank_scope.ok_or(ParseError::Unsupported {
                    offset: token.offset,
                })?;
                let invalid_label = ParseError::Syntax {
                    expected: "anonymous individual label",
                    offset: token.offset,
                };
                let label = &name[2..];
                if !valid_local_name(label) {
                    return Err(invalid_label);
                }
                self.check_iri_len(scope.as_str(), token.offset)?;
                BlankNodeId::try_new(scope.clone(), label.to_owned())
                    .map(Individual::anonymous)
                    .map_err(|_| invalid_label)
            }
            Kind::Full(_) | Kind::Word(_) => self
                .resolve(token, NameRole::NamedIndividual)
                .map(Individual::named),
            _ => Err(ParseError::Syntax {
                expected: "named individual",
                offset: token.offset,
            }),
        }
    }

    fn cardinality(&mut self) -> Result<Cardinality, ParseError> {
        let token = self.take()?;
        if let Kind::Word(digits) = token.kind
            && (digits == "0" || !digits.starts_with('0'))
            && digits.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Cardinality::try_new(digits).map_err(ParseError::Structure);
        }
        Err(ParseError::Syntax {
            expected: "nonnegative integer",
            offset: token.offset,
        })
    }

    fn resolve(&mut self, token: Token<'a>, role: NameRole) -> Result<Iri<String>, ParseError> {
        let offset = token.offset;
        match token.kind {
            Kind::Full(value) => self.resolve_full(value, role, offset),
            Kind::Word(word) if reserved(word) => Err(ParseError::Unsupported { offset }),
            Kind::Word(word) if valid_short(word) => {
                if let Some((prefix, local)) = word.split_once(':')
                    && let Some(namespace) = standard_prefix(prefix)
                {
                    let length = namespace.len().saturating_add(local.len());
                    if length > self.limits.iri_bytes.get() {
                        return Err(ParseError::IriLimit {
                            limit: self.limits.iri_bytes.get(),
                            offset,
                        });
                    }
                    let mut expanded = String::with_capacity(length);
                    expanded.push_str(namespace);
                    expanded.push_str(local);
                    self.resolve_full(&expanded, role, offset)
                } else {
                    self.resolve_name(Name::Short(word), role, offset)
                }
            }
            _ => Err(ParseError::Syntax {
                expected: "Manchester entity name",
                offset,
            }),
        }
    }

    fn resolve_full(
        &mut self,
        value: &str,
        role: NameRole,
        offset: usize,
    ) -> Result<Iri<String>, ParseError> {
        self.check_iri_len(value, offset)?;
        let iri = Iri::parse(value).map_err(|_| ParseError::Syntax {
            expected: "absolute RFC 3987 IRI",
            offset,
        })?;
        let claimed = self.resolve_name(Name::Full(iri), role, offset)?;
        if claimed.as_str() != value {
            return Err(ParseError::ResolutionMismatch { offset });
        }
        Ok(claimed)
    }

    fn resolve_name(
        &mut self,
        name: Name<'_>,
        role: NameRole,
        offset: usize,
    ) -> Result<Iri<String>, ParseError> {
        let iri = (self.resolve)(name, role).ok_or(ParseError::Unresolved { role, offset })?;
        self.check_iri_len(iri.as_str(), offset)?;
        Ok(iri)
    }

    fn check_iri_len(&self, value: &str, offset: usize) -> Result<(), ParseError> {
        if value.len() > self.limits.iri_bytes.get() {
            return Err(ParseError::IriLimit {
                limit: self.limits.iri_bytes.get(),
                offset,
            });
        }
        Ok(())
    }

    fn descend(&self, depth: usize, offset: usize) -> Result<usize, ParseError> {
        if depth == self.limits.depth {
            return Err(ParseError::DepthLimit {
                limit: self.limits.depth,
                offset,
            });
        }
        Ok(depth + 1)
    }

    fn word(&mut self, keyword: &str) -> Result<bool, ParseError> {
        let token = self.peek()?;
        if token.kind == Kind::Word(keyword) {
            self.cursor = token.end;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn take(&mut self) -> Result<Token<'a>, ParseError> {
        let token = self.peek()?;
        self.cursor = token.end;
        Ok(token)
    }

    fn skip_space(&self) -> usize {
        let input = self.input;
        let mut offset = self.cursor;
        loop {
            offset += input.as_bytes()[offset..]
                .iter()
                .take_while(|&&b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
                .count();
            if input.as_bytes().get(offset) != Some(&b'#') {
                break;
            }
            offset += input.as_bytes()[offset..]
                .iter()
                .take_while(|&&b| !matches!(b, b'\r' | b'\n'))
                .count();
        }
        offset
    }

    fn peek(&self) -> Result<Token<'a>, ParseError> {
        let input = self.input;
        let offset = self.skip_space();
        let (kind, end) = match input.as_bytes().get(offset) {
            None => (Kind::End, offset),
            Some(b'(') => (Kind::Open, offset + 1),
            Some(b')') => (Kind::Close, offset + 1),
            Some(b'{') => (Kind::OpenEnumeration, offset + 1),
            Some(b'}') => (Kind::CloseEnumeration, offset + 1),
            Some(b',') => (Kind::Comma, offset + 1),
            Some(b'<') => {
                let tail = &input[offset + 1..];
                let close = tail.find('>').ok_or(ParseError::Syntax {
                    expected: "closing IRI bracket",
                    offset,
                })?;
                (Kind::Full(&tail[..close]), offset + close + 2)
            }
            Some(b'[' | b']' | b'>' | b'"') => {
                return Err(ParseError::Unsupported { offset });
            }
            Some(_) => {
                let len = input.as_bytes()[offset..]
                    .iter()
                    .take_while(|&&b| {
                        !matches!(
                            b,
                            b' ' | b'\t'
                                | b'\r'
                                | b'\n'
                                | b'#'
                                | b'('
                                | b')'
                                | b'<'
                                | b'>'
                                | b'{'
                                | b'}'
                                | b'['
                                | b']'
                                | b','
                                | b'"'
                        )
                    })
                    .count();
                (Kind::Word(&input[offset..offset + len]), offset + len)
            }
        };
        Ok(Token { kind, offset, end })
    }
}

fn valid_short(word: &str) -> bool {
    let local = if let Some((prefix, local)) = word.split_once(':') {
        if !prefix.is_empty()
            && (reserved(prefix) || frame_keyword(prefix) || !valid_name(prefix, is_pn_chars_base))
        {
            return false;
        }
        local
    } else {
        word
    };
    valid_local_name(local)
}

fn valid_local_name(name: &str) -> bool {
    valid_name(name, |ch| is_pn_chars_u(ch) || ch.is_ascii_digit())
}

fn valid_name(name: &str, valid_start: impl FnOnce(char) -> bool) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(valid_start)
        && !name.ends_with('.')
        && chars.all(|ch| is_pn_chars(ch) || ch == '.')
}

fn reserved(word: &str) -> bool {
    word.strip_suffix(':').is_some_and(frame_keyword)
        || matches!(
            word,
            "not"
                | "and"
                | "or"
                | "that"
                | "some"
                | "only"
                | "value"
                | "min"
                | "max"
                | "exactly"
                | "Self"
                | "inverse"
                | "o"
                | "integer"
                | "decimal"
                | "float"
                | "string"
                | "length"
                | "minLength"
                | "maxLength"
                | "pattern"
                | "langRange"
                | "Class"
                | "Datatype"
                | "ObjectProperty"
                | "DataProperty"
                | "AnnotationProperty"
                | "NamedIndividual"
                | "Functional"
                | "InverseFunctional"
                | "Reflexive"
                | "Irreflexive"
                | "Symmetric"
                | "Asymmetric"
                | "Transitive"
        )
}

fn frame_keyword(word: &str) -> bool {
    matches!(
        word,
        "Prefix"
            | "Ontology"
            | "Import"
            | "Annotations"
            | "Class"
            | "Datatype"
            | "ObjectProperty"
            | "DataProperty"
            | "AnnotationProperty"
            | "Individual"
            | "SubClassOf"
            | "EquivalentTo"
            | "DisjointWith"
            | "DisjointUnionOf"
            | "HasKey"
            | "Domain"
            | "Range"
            | "Characteristics"
            | "SubPropertyOf"
            | "InverseOf"
            | "SubPropertyChain"
            | "Types"
            | "Facts"
            | "SameAs"
            | "DifferentFrom"
            | "EquivalentClasses"
            | "DisjointClasses"
            | "EquivalentProperties"
            | "DisjointProperties"
            | "SameIndividual"
            | "DifferentIndividuals"
    )
}

fn standard_prefix(prefix: &str) -> Option<&'static str> {
    match prefix {
        "rdf" => Some("http://www.w3.org/1999/02/22-rdf-syntax-ns#"),
        "rdfs" => Some("http://www.w3.org/2000/01/rdf-schema#"),
        "owl" => Some("http://www.w3.org/2002/07/owl#"),
        "xsd" => Some("http://www.w3.org/2001/XMLSchema#"),
        _ => None,
    }
}
