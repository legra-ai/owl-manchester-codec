//! The allocations one reader hands to the next, and the reader's memory
//! settings.

use std::num::NonZeroUsize;

use memory_budget::reader::{MemoryBudget, MemoryBudgetError};
use tokio::io::AsyncRead;

use super::{DocumentLimits, Lexer, ManchesterReader, Stage, lexer::LexerBuffers};
use crate::{Limits, budget::MemoryPlan, event_budget::EventBudget, prefixes::DocumentPrefixes};

/// The buffers of a finished, failed or abandoned reader, for reading
/// another document with [`ManchesterReader::with_buffers`].
///
/// Reading many small documents this way allocates the input buffer, the tokens
/// of class expressions and the four standard prefixes once. No state of the previous document
/// remains: its prefixes, blank node scope, property resolver, limits and
/// unread bytes are dropped when the buffers are taken.
///
/// The buffers hold no source, so a pool of them keeps no file open. They
/// retain at most the memory budget of the reader they came from and about
/// 4 KiB more. A reader with a smaller budget releases what exceeds it.
#[derive(Default)]
pub struct ReaderBuffers {
    lexer: LexerBuffers,
    prefixes: Option<DocumentPrefixes>,
}

impl ReaderBuffers {
    /// Buffers that no reader has used yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for ReaderBuffers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReaderBuffers").finish_non_exhaustive()
    }
}

impl<R: AsyncRead + Unpin> ManchesterReader<R> {
    /// The smallest memory budget, 512 bytes.
    pub const MINIMUM_MEMORY_BUDGET: MemoryBudget = MemoryPlan::MINIMUM;

    /// The default memory budget: an input buffer of
    /// [`Self::READ_AHEAD_BYTES`].
    pub const DEFAULT_MEMORY_BUDGET: MemoryBudget = MemoryPlan::DEFAULT;

    /// Read `source` in the buffers of an earlier reader. Only allocations
    /// are reused: every setting starts at its default, as in [`Self::new`].
    #[must_use]
    pub fn with_buffers(source: R, limits: DocumentLimits, buffers: ReaderBuffers) -> Self {
        Self {
            lexer: Lexer::new(source, buffers.lexer, limits.token_bytes.get()),
            limits,
            prefixes: buffers.prefixes.unwrap_or_else(DocumentPrefixes::new),
            lookahead: None,
            stage: Stage::Prefixes,
            stopped: false,
            class_expressions: None,
            outside: None,
            on_deviation: None,
            on_facet_number: None,
            blank_scope: None,
            annotation_depth: Limits::ANNOTATION_DEPTH,
            axiom_operand_limit: NonZeroUsize::new(Self::DEFAULT_AXIOM_OPERAND_LIMIT).unwrap(),
            event_budget: EventBudget::for_names(limits.token_bytes.get()),
            has_event: false,
        }
    }

    /// Drop the source and everything read from it, and keep the buffers for
    /// another document. The document need not have ended.
    #[must_use]
    pub fn into_buffers(self) -> ReaderBuffers {
        ReaderBuffers {
            lexer: self.lexer.into_buffers(),
            prefixes: Some(self.prefixes.into_empty()),
        }
    }

    /// Set the budget of the input buffer. It changes speed and memory,
    /// never which events are read or when an event is returned.
    ///
    /// The budget is *not* a cap on the reader's whole heap. What a document
    /// forces the reader to hold comes on top, each part under its own
    /// limit: a token that crosses the end of the buffer, the tokens of a
    /// class expression, the prefix table, and the event being read. The
    /// README lists every part.
    ///
    /// A budget above the default starts at the default and doubles only
    /// while reads fill the buffer, so a slow source never pays for it.
    ///
    /// # Errors
    ///
    /// A budget below [`Self::MINIMUM_MEMORY_BUDGET`].
    pub fn with_memory_budget(mut self, budget: MemoryBudget) -> Result<Self, MemoryBudgetError> {
        self.lexer.set_plan(MemoryPlan::try_new(budget)?);
        Ok(self)
    }
}
