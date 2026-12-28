//! The memory hostile documents make the reader take.

mod outcome;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use outcome::{reader, size};
use owl_manchester_codec::{DocumentEvent, DocumentLimits, ReadFailure};

/// Counts the bytes in use and their maximum.
struct Peak {
    now: AtomicUsize,
    most: AtomicUsize,
}

// SAFETY: every call is passed on to the system allocator unchanged.
unsafe impl GlobalAlloc for Peak {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let now = self.now.fetch_add(layout.size(), Relaxed) + layout.size();
        self.most.fetch_max(now, Relaxed);
        // SAFETY: the caller keeps the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        self.now.fetch_sub(layout.size(), Relaxed);
        // SAFETY: the caller keeps the contract of `dealloc`.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static HEAP: Peak = Peak {
    now: AtomicUsize::new(0),
    most: AtomicUsize::new(0),
};

/// The error, and the most heap the reader took; events are dropped at once.
async fn peak(document: &str, limits: DocumentLimits, event_bytes: usize) -> (ReadFailure, usize) {
    let before = HEAP.now.load(Relaxed);
    HEAP.most.store(before, Relaxed);
    let mut reader =
        reader(document.as_bytes(), 997, limits).with_event_bytes_limit(size(event_bytes));
    loop {
        match reader.next_event().await {
            Ok(event) => assert_ne!(event, None::<DocumentEvent>),
            Err(error) => return (error, HEAP.most.load(Relaxed) - before),
        }
    }
}

// One test: the allocator counts the whole process.
#[tokio::test]
async fn memory_stays_near_the_limits() {
    const EVENT: usize = 1 << 20;
    let limits = DocumentLimits {
        token_bytes: size(16 << 10),
        prefixes: 100,
    };
    let head = "Prefix: : <urn:e:> Ontology: ";
    let wide = format!("Prefix: : <urn:{}:> Ontology: ", "n".repeat(16_000));
    let names = ":a, ".repeat(4000);
    for (document, error) in [
        // A few bytes that stand for many.
        (format!("{wide}SameIndividual: {names}"), "EventLimit"),
        (
            format!(
                "Prefix: : <urn:{}:> Ontology: DisjointClasses: {}",
                "n".repeat(280),
                format!("A{}, ", " or A".repeat(250)).repeat(300)
            ),
            "EventLimit",
        ),
        (
            format!(
                "{wide}Class: A Annotations: Annotations: {}",
                ":a :a, ".repeat(4000)
            ),
            "EventLimit",
        ),
        (
            format!("{head}Class: A SubClassOf: {}", "\n".repeat(4_000_000)),
            "ClassExpression",
        ),
        (
            format!("{head}Class: A SubClassOf: {}", "(".repeat(4_000_000)),
            "ClassExpression",
        ),
        (
            format!("{head}Class: A Annotations: :a \"{}", "x".repeat(4_000_000)),
            "TokenLimit",
        ),
        (
            format!("{head}{}", "Annotations: ".repeat(1_000_000)),
            "AnnotationDepthLimit",
        ),
        (
            (0..100_000)
                .map(|index| format!("Prefix: p{index}: <urn:{index}>\n"))
                .collect(),
            "PrefixLimit",
        ),
    ] {
        let (seen, bytes) = peak(&document, limits, EVENT).await;
        let seen = format!("{:?}", seen.error);
        assert!(seen.starts_with(error), "{seen}");
        // Growing lists take up to twice their length, and three times while
        // they move.
        assert!(bytes < 3 * EVENT, "{bytes} bytes for {error}");
    }
}
