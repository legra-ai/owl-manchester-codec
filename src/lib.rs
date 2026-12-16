//! Bounded OWL 2 Manchester editor codecs and an async document reader.

mod class_expression;
mod data_range;
mod document;
mod limits;
mod literal;
mod name;
mod parse_error;
mod parser;
mod render;
mod writer;

pub use class_expression::{parse_class_expression, parse_class_expression_with_scope};
pub use data_range::parse_data_range;
pub use document::{DocumentEvent, DocumentLimits, ManchesterReader, ReadError};
pub use limits::Limits;
pub(crate) use limits::MAX_DEPTH;
pub use name::{Name, NameRole};
pub use parse_error::ParseError;
pub(crate) use parser::{
    Kind, Parser, Token, frame_keyword, reserved, standard_prefix, valid_local_name, valid_name,
    valid_short,
};
pub use render::{
    RenderError, RenderLimits, render_class_expression, render_data_range, render_individual_fact,
};
pub use writer::{AsyncManchesterWriter, ManchesterWriter, WriteError};
