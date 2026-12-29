//! [`Places`]: the lines of the offsets that errors report.

use std::num::NonZeroU64;

use rdf_structural_model::DocumentPosition;

/// A place that an error found later may be about, or where an event starts.
#[derive(Clone, Copy)]
pub(in crate::document) enum Mark {
    /// The token read last.
    Token,
    /// The comment read last.
    Comment,
    /// The keyword of the clause, frame or declaration being read.
    Clause,
    /// The list item being read.
    Item,
    /// The class or data range operand read last.
    Operand,
    /// The first token of the event read last.
    Event,
}

#[derive(Clone, Copy)]
struct Place {
    offset: usize,
    /// The line, once the text has left the input buffer.
    line: Option<NonZeroU64>,
}

impl Place {
    const START: Self = Self {
        offset: 0,
        line: None,
    };
}

/// Finds the line of an offset in text that may have left the input buffer.
///
/// Lines are counted only over text that leaves the buffer, so a mark costs
/// one store.
pub(super) struct Places {
    /// The position of the first byte in the input buffer.
    front: DocumentPosition,
    /// The position of the last comment, from which the next one is counted.
    comment: DocumentPosition,
    /// By [`Mark`].
    marks: [Place; 6],
    /// The position of the last event that was asked for, from which the next
    /// one is counted.
    event: DocumentPosition,
    /// Whether the next token starts an event.
    event_is_next: bool,
    /// Offsets of the line feeds that left the buffer since the start of the
    /// operand.
    // bounded: one per byte of an operand, at most `operand_end` less its
    // start, which is the limit on its source bytes.
    line_feeds: Vec<usize>,
    /// The first offset the operand being read cannot reach, or 0 outside
    /// operands.
    operand_end: usize,
    /// Where a token that crosses the end of the input buffer is refused, if
    /// that is not its start.
    fault: Option<DocumentPosition>,
}

impl Places {
    /// The most line feeds that room is kept for between documents.
    const MAX_KEPT: usize = 128;

    /// The places of a new document, in the allocation of `line_feeds`.
    pub(super) fn new(mut line_feeds: Vec<usize>) -> Self {
        line_feeds.clear();
        Self {
            front: DocumentPosition::START,
            comment: DocumentPosition::START,
            marks: [Place::START; 6],
            event: DocumentPosition::START,
            event_is_next: false,
            line_feeds,
            operand_end: 0,
            fault: None,
        }
    }

    pub(super) fn into_buffer(mut self) -> Vec<usize> {
        self.line_feeds.clear();
        self.line_feeds.shrink_to(Self::MAX_KEPT);
        self.line_feeds
    }

    fn front_offset(&self) -> usize {
        usize::try_from(self.front.byte_offset()).unwrap_or(usize::MAX)
    }

    /// Mark `offset`, which is in the input buffer or its end.
    #[inline]
    pub(super) fn mark(&mut self, mark: Mark, offset: usize) {
        self.marks[mark as usize] = Place { offset, line: None };
    }

    /// The position of a comment at `offset` in `buffer`, the whole input
    /// buffer. The bytes before it are counted once for all comments.
    pub(super) fn comment_position(&mut self, offset: usize, buffer: &[u8]) -> DocumentPosition {
        self.comment = self.count(self.comment, offset, buffer);
        self.comment
    }

    /// The position of the event read last, given the whole input buffer. The
    /// bytes before it are counted once for all events.
    pub(super) fn event_position(&mut self, buffer: &[u8]) -> DocumentPosition {
        let Place { offset, line } = self.marks[Mark::Event as usize];
        self.event = match line {
            Some(line) => DocumentPosition::new(offset as u64, line),
            None => self.count(self.event, offset, buffer),
        };
        self.event
    }

    /// The position of `offset`, which is in `buffer`, the whole input buffer,
    /// counted from an earlier position.
    fn count(&self, earlier: DocumentPosition, offset: usize, buffer: &[u8]) -> DocumentPosition {
        let earlier = if earlier.byte_offset() < self.front.byte_offset() {
            self.front
        } else {
            earlier
        };
        let front = self.front_offset();
        let from = usize::try_from(earlier.byte_offset()).unwrap_or(usize::MAX);
        earlier.after(&buffer[from - front..offset - front])
    }

    /// The next token starts an event: an item of the clause being read.
    pub(super) const fn start_event_at_next(&mut self) {
        self.event_is_next = true;
    }

    /// A token starts at `offset`, which is in the input buffer.
    #[inline]
    pub(super) fn start_token(&mut self, offset: usize) {
        if std::mem::take(&mut self.event_is_next) {
            self.mark(Mark::Event, offset);
        }
    }

    /// Mark the token that ended an operand. It may have left the buffer
    /// while it was read.
    pub(super) fn mark_boundary(&mut self, offset: usize) {
        let line = (offset < self.front_offset()).then(|| self.passed_line(offset));
        self.marks[Mark::Token as usize] = Place { offset, line };
    }

    /// The token read last is the keyword of a clause, with which an event
    /// starts.
    pub(super) fn start_clause(&mut self) {
        self.marks[Mark::Clause as usize] = self.marks[Mark::Token as usize];
        self.marks[Mark::Event as usize] = self.marks[Mark::Token as usize];
    }

    /// The token read last starts an item.
    pub(super) fn start_item_at_token(&mut self) {
        self.marks[Mark::Item as usize] = self.marks[Mark::Token as usize];
    }

    /// An operand of at most `limit` bytes starts at `offset`.
    pub(super) fn start_operand(&mut self, offset: usize, limit: usize) {
        self.mark(Mark::Operand, offset);
        self.line_feeds.clear();
        self.operand_end = offset.saturating_add(limit).saturating_add(1);
    }

    pub(super) fn end_operand(&mut self) {
        self.operand_end = 0;
    }

    /// All of `buffer`, the whole input buffer, is about to be dropped.
    pub(super) fn pass(&mut self, buffer: &[u8]) {
        let front = self.front_offset();
        // From one mark to the next, so that each byte is counted once.
        let mut buffered = self.marks.each_mut();
        buffered.sort_unstable_by_key(|place| place.offset);
        let mut counted = 0;
        for place in buffered {
            if place.line.is_none() {
                let index = place.offset - front;
                self.front = self.front.after(&buffer[counted..index]);
                counted = index;
                place.line = Some(self.front.line());
            }
        }
        self.front = self.front.after(&buffer[counted..]);
        if self.operand_end > front {
            let start = self.marks[Mark::Operand as usize].offset.max(front) - front;
            let end = buffer.len().min(self.operand_end - front);
            let operand = buffer.get(start..end).unwrap_or_default();
            let feeds = operand
                .iter()
                .enumerate()
                .filter(|&(_, &byte)| byte == b'\n');
            self.line_feeds
                .extend(feeds.map(|(index, _)| front + start + index));
        }
    }

    /// The line of `offset`, which has left the buffer: exact for a marked
    /// place, inside the last operand, and elsewhere up to the end of the
    /// line that a marked place is on.
    fn passed_line(&self, offset: usize) -> NonZeroU64 {
        let marks = self.marks.iter();
        let nearest = marks
            .filter(|place| place.offset <= offset)
            .max_by_key(|place| place.offset);
        let Some(Place {
            offset: from,
            line: Some(line),
        }) = nearest
        else {
            return NonZeroU64::MIN;
        };
        let feeds = self.line_feeds.iter();
        let between = feeds.filter(|&&feed| (*from..offset).contains(&feed));
        line.saturating_add(between.count() as u64)
    }

    /// The token at `start` is refused behind its first bytes, `before`. They
    /// may have left `buffer`, the whole input buffer.
    pub(super) fn refuse_after(&mut self, start: usize, before: &[u8], buffer: &[u8]) {
        self.fault = Some(self.position(start, buffer).after(before));
    }

    /// The position of `offset`, given the whole input buffer.
    pub(super) fn position(&self, offset: usize, buffer: &[u8]) -> DocumentPosition {
        if let Some(fault) = self.fault
            && fault.byte_offset() == offset as u64
        {
            return fault;
        }
        match offset.checked_sub(self.front_offset()) {
            Some(index) => self.front.after(&buffer[..index.min(buffer.len())]),
            None => DocumentPosition::new(offset as u64, self.passed_line(offset)),
        }
    }
}
