//! Bounded OWL 2 Manchester editor codecs and an async document reader.

mod advice;
mod budget;
mod class_expression;
mod data_range;
mod document;
mod event_budget;
#[cfg(feature = "format")]
mod format;
mod limits;
mod literal;
mod name;
mod parse_error;
mod parser;
mod prefixes;
mod read_ahead;
mod render;
mod reported_name;
mod short_number;
mod tokens;
mod writer;

pub(crate) use class_expression::parse_class_tokens;
pub use class_expression::{parse_class_expression, parse_class_expression_with_scope};
pub use data_range::parse_data_range;
pub(crate) use data_range::parse_data_range_tokens;
pub use document::{
    Deviation, DocumentEvent, DocumentLimits, FacetNumber, GrammarDeviation, ManchesterReader,
    ReadError, ReadFailure, ReaderBuffers,
};
#[cfg(feature = "format")]
pub use format::ManchesterFormat;
pub use limits::Limits;
pub use memory_budget::reader::{MemoryBudget, MemoryBudgetError};
pub use name::{Name, NameRole};
pub use owl_structural_model::{
    Comment, CommentPlace, DeclarationContext, DeclarationFacts, DeclarationLookupError,
    DocumentSummary, EventComments, EventNumber, ImportIri, Occurrences, OntologyHeader,
};
pub use parse_error::ParseError;
pub(crate) use parser::{Kind, Parser, Token, frame_keyword, keyword, reserved};
pub use rdf_structural_model::DocumentPosition;
pub use render::{
    RenderError, RenderLimits, render_class_expression, render_data_range, render_individual_fact,
};
pub use reported_name::ReportedName;
pub use writer::{ManchesterWriter, WriteError};
