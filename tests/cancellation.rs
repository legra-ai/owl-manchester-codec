//! Dropped futures never lead to wrong data: the next call refuses.

mod outcome;

use std::future::Future;
use std::io;
use std::pin::{Pin, pin};
use std::task::{Context, Poll, Waker};

use outcome::{EVERYTHING, configured, iri, outcome, reader, size};
use owl_manchester_codec::{
    DocumentEvent, DocumentLimits, ManchesterWriter, ReadError, ReadFailure, RenderLimits,
    WriteError,
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

fn limits() -> DocumentLimits {
    DocumentLimits {
        token_bytes: size(4096),
        prefixes: 8,
    }
}

fn poll<F: Future>(future: F) -> Poll<F::Output> {
    pin!(future).poll(&mut Context::from_waker(Waker::noop()))
}

/// Delivers `piece` bytes per read and is pending once, before read number
/// `pending`.
struct Halting<'a> {
    rest: &'a [u8],
    piece: usize,
    pending: Option<usize>,
}

impl AsyncRead for Halting<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.pending == Some(0) {
            self.pending = None;
            return Poll::Pending;
        }
        self.pending = self.pending.map(|left| left - 1);
        let count = self.piece.min(self.rest.len()).min(buffer.remaining());
        let (now, rest) = self.rest.split_at(count);
        buffer.put_slice(now);
        self.rest = rest;
        Poll::Ready(Ok(()))
    }
}

/// The events before the read that was dropped, and whether one was.
fn read_with_one_drop(piece: usize, pending: usize) -> (Vec<DocumentEvent>, bool) {
    let source = Halting {
        rest: EVERYTHING.as_bytes(),
        piece,
        pending: Some(pending),
    };
    let mut reader = configured(source, limits());
    let mut events = Vec::new();
    loop {
        // A future that is never polled does nothing.
        drop(reader.next_event());
        match poll(reader.next_event()) {
            Poll::Ready(event) => match event.unwrap() {
                Some(event) => events.push(event),
                None => return (events, false),
            },
            Poll::Pending => {
                for _ in 0..2 {
                    let next = poll(reader.next_event());
                    assert!(matches!(
                        next,
                        Poll::Ready(Err(ReadFailure {
                            error: ReadError::Stopped,
                            position: None
                        }))
                    ));
                }
                return (events, true);
            }
        }
    }
}

#[tokio::test]
async fn a_read_dropped_at_any_await_stops_the_reader() {
    let whole = outcome(reader(EVERYTHING.as_bytes(), usize::MAX, limits())).await;
    assert_eq!(whole.failure, None);
    for piece in [1, 5] {
        let mut dropped = 0;
        for pending in 0.. {
            let (events, cancelled) = read_with_one_drop(piece, pending);
            assert_eq!(events, whole.events[..events.len()], "read {pending}");
            if !cancelled {
                assert_eq!(events.len(), whole.events.len());
                break;
            }
            dropped += 1;
        }
        assert!(dropped >= EVERYTHING.len() / piece, "{dropped}");
    }
}

/// Takes one byte per write and is pending once, before call `pending`.
struct Sink {
    written: Vec<u8>,
    pending: Option<usize>,
}

impl Sink {
    fn halts(&mut self) -> bool {
        let halt = self.pending == Some(0);
        self.pending = if halt {
            None
        } else {
            self.pending.map(|left| left - 1)
        };
        halt
    }
}

impl AsyncWrite for Sink {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        if self.halts() {
            return Poll::Pending;
        }
        self.written.push(bytes[0]);
        Poll::Ready(Ok(1))
    }

    fn poll_flush(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        if self.halts() {
            return Poll::Pending;
        }
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// Writes all events, stopping at a dropped write. Returns the output and
/// whether a write was dropped.
fn write_with_one_drop(events: &[DocumentEvent], pending: Option<usize>) -> (Vec<u8>, bool) {
    let mut sink = Sink {
        written: Vec::new(),
        pending,
    };
    let dropped = write_until_dropped(events, &mut sink);
    (sink.written, dropped)
}

fn write_until_dropped(events: &[DocumentEvent], sink: &mut Sink) -> bool {
    let limits = RenderLimits {
        output_bytes: size(4096),
        iri_bytes: size(300),
        depth: 32,
    };
    let mut writer = ManchesterWriter::new(sink, limits)
        .unwrap()
        .with_blank_scope(iri("urn:scope"));
    for event in events {
        drop(writer.write_event(event));
        match poll(writer.write_event(event)) {
            Poll::Ready(written) => written.unwrap(),
            Poll::Pending => {
                for event in [event, &DocumentEvent::End] {
                    let next = poll(writer.write_event(event));
                    assert!(matches!(next, Poll::Ready(Err(WriteError::Stopped))));
                }
                assert!(matches!(writer.finish(), Err(WriteError::Stopped)));
                return true;
            }
        }
    }
    writer.finish().unwrap();
    false
}

#[tokio::test]
async fn a_write_dropped_at_any_await_stops_the_writer() {
    let events = outcome(reader(EVERYTHING.as_bytes(), usize::MAX, limits()))
        .await
        .events;
    let (whole, _) = write_with_one_drop(&events, None);
    // One await per byte, and one for the flush.
    for pending in 0..=whole.len() {
        let (written, dropped) = write_with_one_drop(&events, Some(pending));
        assert!(dropped, "write {pending}");
        assert_eq!(written, whole[..pending]);
    }
}
