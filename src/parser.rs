//! Bounded recursive-descent parser for one Manchester editor field.

mod class;
mod lexer;
mod lexical;
mod operand;
mod state;

pub(crate) use lexical::{frame_keyword, reserved};
pub(crate) use state::{Kind, Parser, PrimaryForm, Restriction, Token};
