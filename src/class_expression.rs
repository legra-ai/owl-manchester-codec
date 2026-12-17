use iri_rfc3987::Iri;
use owl_structural_model::ClassExpression;

use crate::tokens::TokenBuffer;
use crate::{Limits, Name, NameRole, ParseError, Parser};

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
    limits.admit(input.len())?;
    let mut tokens = TokenBuffer::default();
    tokens.lex_text(input)?;
    parse_class_tokens(&tokens, input.len(), limits, blank_scope, resolve)
}

/// Parse a class expression from tokens lexed from `span` source bytes.
pub(crate) fn parse_class_tokens(
    tokens: &TokenBuffer,
    span: usize,
    limits: Limits,
    blank_scope: Option<&Iri<String>>,
    resolve: impl FnMut(Name<'_>, NameRole) -> Option<Iri<String>>,
) -> Result<ClassExpression, ParseError> {
    limits.admit(span)?;
    let mut parser = Parser::new(tokens, span, limits, blank_scope, resolve);
    let expression = parser.disjunction(0)?;
    parser.require_end("end of expression")?;
    Ok(expression)
}
