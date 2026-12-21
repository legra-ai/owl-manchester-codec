//! Reading under every memory budget: same events, same promptness.

mod support;

use std::pin::{Pin, pin};
use std::task::{Context, Poll, Waker};

use owl_manchester_codec::{ManchesterReader, MemoryBudget};
use support::{DataProperties, document_limits};
use tokio::io::{AsyncRead, ReadBuf};

type SliceReader<'a> = ManchesterReader<&'a [u8]>;

const DATA: DataProperties = DataProperties(&["d"]);

/// Budgets from the minimum to far beyond every document below.
fn budgets() -> impl Iterator<Item = MemoryBudget> {
    let minimum = SliceReader::MINIMUM_MEMORY_BUDGET.bytes();
    [minimum, minimum + 1, 1024, 4096, 1 << 16, 1 << 20]
        .into_iter()
        .map(MemoryBudget::new)
        .chain([SliceReader::DEFAULT_MEMORY_BUDGET])
}

fn reader<R: AsyncRead + Unpin>(source: R, budget: MemoryBudget) -> ManchesterReader<R> {
    DATA.configure(ManchesterReader::new(source, document_limits()))
        .with_memory_budget(budget)
        .unwrap()
}

/// Delivers the released bytes, then stays pending; counts its polls.
struct Stalling<'a> {
    released: &'a [u8],
    polls: usize,
}

impl AsyncRead for &mut Stalling<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        self.polls += 1;
        if self.released.is_empty() {
            return Poll::Pending;
        }
        let (now, rest) = self
            .released
            .split_at(self.released.len().min(buffer.remaining()));
        buffer.put_slice(now);
        self.released = rest;
        Poll::Ready(Ok(()))
    }
}

const HEAD: &str = "Prefix: : <urn:e:>\nOntology: <urn:o> <urn:o:1>\n";

#[test]
fn an_event_is_returned_once_its_bytes_have_arrived() {
    // The delimiter after a name ends it, and a list item ends at the comma
    // or keyword that follows it.
    let label = "x".repeat(3000);
    let released = [
        (2, HEAD.to_owned()),
        (3, format!("{HEAD}Class: :A ")),
        (4, format!("{HEAD}Class: :A SubClassOf: :p some :B, ")),
        (
            5,
            format!("{HEAD}Class: :A SubClassOf: :p some :B, :C Annotations: "),
        ),
        (
            6,
            format!("{HEAD}Class: :A SubClassOf: :p some :B, :C Annotations: :l \"{label}\"@en, "),
        ),
    ];
    for budget in budgets() {
        for (expected, document) in &released {
            let mut source = Stalling {
                released: document.as_bytes(),
                polls: 0,
            };
            let mut reader = reader(&mut source, budget);
            let mut cx = Context::from_waker(Waker::noop());
            for number in 1..=*expected {
                let pull = pin!(reader.next_event()).poll(&mut cx);
                assert!(
                    matches!(pull, Poll::Ready(Ok(Some(_)))),
                    "{budget:?} withheld event {number} of {expected}: {pull:?}"
                );
            }
            assert!(pin!(reader.next_event()).poll(&mut cx).is_pending());
        }
    }
}

#[test]
fn the_source_is_read_only_while_polled() {
    for budget in budgets() {
        let document = format!("{HEAD}Class: :A ");
        let mut source = Stalling {
            released: document.as_bytes(),
            polls: 0,
        };
        let mut reader = reader(&mut source, budget);
        drop(reader.next_event());
        let mut cx = Context::from_waker(Waker::noop());
        for _ in 0..3 {
            assert!(pin!(reader.next_event()).poll(&mut cx).is_ready());
        }
        drop(reader);
        // The document fits in one read of any budget.
        assert_eq!(source.polls, 1, "{budget:?}");
    }
}

#[tokio::test]
async fn every_budget_reads_the_same_events() {
    let body: String = (0..60)
        .map(|index: usize| {
            let long = "x".repeat(if index.is_multiple_of(7) { 3000 } else { index });
            format!(
                "Class: :C{index}\n Annotations: :l \"ü{long}\"@en\n \
                 SubClassOf: :p some (:A or :B), :d some xsd:integer\n\
                 Individual: :i{index} Facts: :p :i, :d {index}\n"
            )
        })
        .collect();
    let document = format!("{HEAD}{body}");
    let expected = DATA.read(&document).await;
    assert_eq!(expected.len(), 3 + 60 * 7);
    for budget in budgets() {
        let (events, end, _) = support::drain(reader(document.as_bytes(), budget)).await;
        assert_eq!((events, end.as_str()), (expected.clone(), "Ok(None)"));
    }
}

#[test]
fn a_budget_below_the_minimum_is_a_typed_error() {
    let minimum = SliceReader::MINIMUM_MEMORY_BUDGET;
    let budget = MemoryBudget::new(minimum.bytes() - 1);
    let Err(error) = SliceReader::new(b"", document_limits()).with_memory_budget(budget) else {
        panic!("{budget:?} was accepted");
    };
    assert_eq!((error.requested(), error.minimum()), (budget, minimum));
}
