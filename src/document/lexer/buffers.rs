//! The lexer's allocations, apart from any document.

use super::{
    Lexer,
    source::{Source, SourceBuffers},
};
use crate::{budget::MemoryPlan, tokens::TokenBuffer};

/// Empty buffers for a [`Lexer`].
#[derive(Default)]
pub(in crate::document) struct LexerBuffers {
    source: SourceBuffers,
    operand: TokenBuffer,
}

impl LexerBuffers {
    /// The most scratch space for a split token that is kept.
    pub(super) const MAX_SPILL: usize = 1024;
}

impl<R> Lexer<R> {
    /// Reads `source` in the allocations of `buffers`.
    pub fn new(source: R, buffers: LexerBuffers, limit: usize) -> Self {
        Self {
            source: Source::new(source, buffers.source, limit),
            operand: buffers.operand,
        }
    }

    /// The emptied buffers.
    pub fn into_buffers(self) -> LexerBuffers {
        let mut operand = self.operand;
        operand.release();
        LexerBuffers {
            source: self.source.into_buffers(),
            operand,
        }
    }

    pub fn set_plan(&mut self, plan: MemoryPlan) {
        self.source.input.set_plan(plan);
    }
}
