//! The futures are `Send`, so that a server can run them on any thread.

use std::num::NonZeroUsize;

use owl_manchester_codec::{
    DocumentEvent, DocumentLimits, ManchesterReader, ManchesterWriter, RenderLimits,
};
use owl_structural_model::NoDeclarations;
use tokio::io::{AsyncRead, AsyncWrite};

fn assert_send<T: Send>(value: T) -> T {
    value
}

/// Compiles only while every public future is `Send` for a `Send` source or
/// sink.
#[test]
fn public_futures_are_send() {
    fn check<S: AsyncRead + AsyncWrite + Unpin + Send>(source: S, sink: S) {
        let limits = DocumentLimits {
            token_bytes: NonZeroUsize::MIN,
            prefixes: 0,
        };
        let mut reader = ManchesterReader::new(source, limits);
        drop(assert_send(reader.next_event()));
        let mut reader = reader.with_declaration_context(NoDeclarations);
        drop(assert_send(reader.next_event()));
        let limits = RenderLimits {
            output_bytes: NonZeroUsize::MIN,
            iri_bytes: NonZeroUsize::MIN,
            depth: 0,
        };
        let mut writer = ManchesterWriter::new(sink, limits).unwrap();
        drop(assert_send(writer.write_event(&DocumentEvent::End)));
        assert_send((reader, writer));
    }
    check(tokio::io::empty(), tokio::io::empty());
}
