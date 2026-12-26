//! [`ReadAhead`]: the input buffer, sized by the memory budget.

use std::future::poll_fn;
use std::io;
use std::pin::pin;
use std::task::{Context, Poll, ready};

use rdf_winnow::ByteOrderMark;
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::budget::MemoryPlan;

/// Buffers a source. It reads only when no byte is left, one read at a time
/// and only while polled, so no byte that has arrived waits for a later one.
pub(crate) struct ReadAhead<R> {
    source: R,
    // bounded: at most `max_capacity`.
    bytes: Vec<u8>,
    /// `bytes[start..]` is not consumed yet; at most `bytes.len()`.
    start: usize,
    /// Whether the document has begun, after a byte order mark if it has one.
    begun: bool,
    /// The size of the buffer from the next read on.
    capacity: usize,
    /// The size up to which reads that fill the buffer double it.
    max_capacity: usize,
}

impl<R> ReadAhead<R> {
    /// Reads `source` into `buffer`, whatever it held before.
    pub(crate) fn new(source: R, mut buffer: Vec<u8>) -> Self {
        buffer.clear();
        let plan = MemoryPlan::DEFAULT_PLAN;
        Self {
            source,
            bytes: buffer,
            start: 0,
            begun: false,
            capacity: plan.first_input(),
            max_capacity: plan.max_input(),
        }
    }

    /// Size the buffer by `plan` from the next read on.
    pub(crate) fn set_plan(&mut self, plan: MemoryPlan) {
        self.capacity = plan.first_input();
        self.max_capacity = plan.max_input();
    }

    /// The emptied buffer, no larger than planned.
    pub(crate) fn into_buffer(mut self) -> Vec<u8> {
        self.bytes.clear();
        self.bytes.shrink_to(self.max_capacity);
        self.bytes
    }

    /// The bytes read but not consumed.
    pub(crate) fn buffer(&self) -> &[u8] {
        &self.bytes[self.start..]
    }

    /// Everything in the buffer, consumed or not.
    pub(crate) fn whole(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn consume(&mut self, count: usize) {
        self.start = (self.start + count).min(self.bytes.len());
    }

    /// Empty the buffer, whose bytes are all consumed, and give it its
    /// planned size.
    fn make_room(&mut self) {
        self.bytes.clear();
        self.start = 0;
        // A larger buffer left by an earlier document is used in full,
        // within the plan.
        self.bytes.shrink_to(self.max_capacity);
        self.capacity = self.capacity.max(self.bytes.capacity());
        if self.bytes.capacity() < self.capacity {
            // Nothing needs copying, so the old buffer goes first.
            self.bytes = Vec::new();
            self.bytes.reserve_exact(self.capacity);
        }
    }

    /// Start after a byte order mark if the document has one. Until a byte
    /// follows it, or shows that there is none, nothing is unconsumed and the
    /// next read adds to the buffer.
    #[cold]
    fn begin(&mut self, complete: bool) {
        let skip = ByteOrderMark::skip(&self.bytes, complete);
        self.start = skip.unwrap_or(self.bytes.len());
        self.begun = complete || self.start < self.bytes.len();
    }
}

impl<R: AsyncRead + Unpin> ReadAhead<R> {
    /// Read once when no byte is left; [`Self::buffer`] is then empty only
    /// at the end of the source. Returns the length of the byte order mark
    /// that was skipped, which only the first call can find.
    ///
    /// The future is one pointer, because every token's future contains it.
    pub(crate) fn fill(&mut self) -> impl Future<Output = io::Result<usize>> {
        poll_fn(|cx| self.poll_fill(cx))
    }

    /// A pending poll keeps what it has read, so the next one goes on.
    fn poll_fill(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<usize>> {
        let mut skipped = 0;
        while self.start == self.bytes.len() {
            if self.begun || self.bytes.is_empty() {
                self.make_room();
            }
            let count = ready!(pin!(self.source.read_buf(&mut self.bytes)).poll(cx))?;
            if count >= self.capacity {
                // The source may have had more to give.
                self.capacity = (2 * self.capacity).min(self.max_capacity);
            }
            if !self.begun {
                self.begin(count == 0);
                skipped = self.start;
            }
            if count == 0 {
                break;
            }
        }
        Poll::Ready(Ok(skipped))
    }
}
