//! Bounded recursive-descent parser for one Manchester editor field.

mod class;
mod lexer;
mod lexical;
mod operand;
mod state;

pub(crate) use lexical::{
    frame_keyword, reserved, standard_prefix, valid_local_name, valid_name, valid_short,
};
pub(crate) use state::{Kind, Parser, PrimaryForm, Restriction, Token};
