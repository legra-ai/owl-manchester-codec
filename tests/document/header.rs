use std::{future::poll_fn, task::Poll};

use owl_manchester_codec::{DocumentEvent, ManchesterReader, ReadError, ReadFailure};
use owl_structural_model::OntologyId;
use tokio::io::{AsyncWriteExt, duplex};

use super::common::{iri, limits};

#[tokio::test]
async fn streams_prefix_identity_and_import_events_in_source_order() {
    let text = "# Ontologie 🦉\r\nPrefix: : <https://example.org/> Prefix: ex: <urn:ex:>\n\
        Prefix: owl: <http://www.w3.org/2002/07/owl#>\nOntology: étude ex:v1 # version\n\
        Import: owl:Thing\nImport: <urn:package>\nImport: :local";
    let mut reader = ManchesterReader::new(text.as_bytes(), limits(80, 3));
    for (name, namespace) in [
        ("", "https://example.org/"),
        ("ex", "urn:ex:"),
        ("owl", "http://www.w3.org/2002/07/owl#"),
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Prefix {
                name: name.to_owned(),
                namespace: iri(namespace),
            })
        );
    }
    assert_eq!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Ontology(OntologyId::versioned(
            iri("https://example.org/étude"),
            iri("urn:ex:v1")
        ),))
    );
    for import in [
        "http://www.w3.org/2002/07/owl#Thing",
        "urn:package",
        "https://example.org/local",
    ] {
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Import(iri(import)))
        );
    }
    assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
    assert_eq!(reader.next_event().await.unwrap(), None);
}

#[tokio::test]
async fn accepts_anonymous_and_named_identities_and_reports_frame_boundary() {
    for (input, expected) in [
        ("Ontology:", OntologyId::anonymous()),
        (
            "Ontology:<urn:ontology>",
            OntologyId::named(iri("urn:ontology")),
        ),
    ] {
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 0));
        assert_eq!(
            reader.next_event().await.unwrap(),
            Some(DocumentEvent::Ontology(expected))
        );
        assert_eq!(reader.next_event().await.unwrap(), Some(DocumentEvent::End));
    }
    let mut reader = ManchesterReader::new(
        b"Ontology: EquivalentProperties: <urn:C>, <urn:D>".as_slice(),
        limits(64, 0),
    );
    assert_eq!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Ontology(OntologyId::anonymous()))
    );
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::Unsupported { offset: 10, .. },
            ..
        })
    ));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::Stopped,
            ..
        })
    ));
}

#[tokio::test]
async fn refuses_bad_header_syntax_and_prefix_rebinding() {
    for input in [
        "",
        "Prefix: ex: <urn:ex:>",
        "Prefix: Import: <urn:x> Ontology:",
        "Prefix: .bad: <urn:x> Ontology:",
        "Prefix: owl: <urn:changed> Ontology:",
        "Prefix: ex: <urn:x> Prefix: ex: <urn:x> Ontology:",
        "Ontology: ex:id",
        "Ontology: <relative>",
        "Ontology: <urn:broken",
        "Ontology: <urn:1> <urn:2> <urn:3>",
        "Ontology: Import:",
        "Ontology: Import: <urn:input> Prefix: ex: <urn:late>",
        "Import: <urn:early> Ontology:",
    ] {
        let mut reader = ManchesterReader::new(input.as_bytes(), limits(64, 4));
        loop {
            match reader.next_event().await {
                Ok(Some(DocumentEvent::End) | None) => panic!("accepted malformed header: {input}"),
                Ok(Some(_)) => {}
                Err(_) => break,
            }
        }
        assert!(matches!(
            reader.next_event().await,
            Err(ReadFailure {
                error: ReadError::Stopped,
                ..
            })
        ));
    }
}

#[tokio::test]
async fn guards_token_prefix_expansion_and_utf8_limits() {
    let mut reader = ManchesterReader::new(
        b"Prefix: a: <urn:a:> Prefix: b: <urn:b:> Ontology:".as_slice(),
        limits(24, 1),
    );
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Prefix { .. }))
    ));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::PrefixLimit { limit: 1, .. },
            ..
        })
    ));

    let mut reader = ManchesterReader::new(b"Ontology: xsd:string".as_slice(), limits(20, 0));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::TokenLimit { limit: 20, .. },
            ..
        })
    ));

    let mut reader = ManchesterReader::new(b"Ontology: <urn:\xff>".as_slice(), limits(24, 0));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::Utf8 { offset: 10 },
            ..
        })
    ));

    let mut reader =
        ManchesterReader::new(b"# bad \xff comment\nOntology:".as_slice(), limits(24, 0));
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::Utf8 { offset: 0 },
            ..
        })
    ));
}

#[tokio::test]
async fn yields_without_eof_and_cancelled_input_leaves_the_reader_stopped() {
    let (mut writer, input) = duplex(512);
    writer
        .write_all(b"Prefix: : <urn:scope:> Ontology: Import: <urn:ready>")
        .await
        .unwrap();
    let mut reader = ManchesterReader::new(input, limits(32, 1));
    for expected in [
        DocumentEvent::Prefix {
            name: String::new(),
            namespace: iri("urn:scope:"),
        },
        DocumentEvent::Ontology(OntologyId::anonymous()),
        DocumentEvent::Import(iri("urn:ready")),
    ] {
        let mut call = std::pin::pin!(reader.next_event());
        poll_fn(|cx| {
            let Poll::Ready(result) = call.as_mut().poll(cx) else {
                panic!("reader waited after a complete event");
            };
            assert_eq!(result.unwrap().as_ref(), Some(&expected));
            Poll::Ready(())
        })
        .await;
    }
    writer.write_all(b"Import: <urn:partial").await.unwrap();
    {
        let mut call = std::pin::pin!(reader.next_event());
        poll_fn(|cx| {
            assert!(call.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
    }
    assert!(matches!(
        reader.next_event().await,
        Err(ReadFailure {
            error: ReadError::Stopped,
            ..
        })
    ));
}

#[tokio::test]
async fn delivering_one_import_keeps_read_ahead_bounded_on_large_input() {
    use std::{cell::Cell, io, pin::Pin, task::Context};

    use tokio::io::{AsyncRead, ReadBuf};

    struct Metered<'a> {
        input: &'a [u8],
        bytes_read: &'a Cell<usize>,
    }

    impl AsyncRead for Metered<'_> {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
            buffer: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            let len = self.input.len().min(buffer.remaining());
            buffer.put_slice(&self.input[..len]);
            self.input = &self.input[len..];
            self.bytes_read.set(self.bytes_read.get() + len);
            Poll::Ready(Ok(()))
        }
    }

    let input = format!("Ontology: {}", "Import: <urn:next>\n".repeat(50_000));
    let bytes_read = Cell::new(0);
    let source = Metered {
        input: input.as_bytes(),
        bytes_read: &bytes_read,
    };
    let mut reader = ManchesterReader::new(source, limits(24, 0));
    assert!(matches!(
        reader.next_event().await,
        Ok(Some(DocumentEvent::Ontology(_)))
    ));
    assert_eq!(
        reader.next_event().await.unwrap(),
        Some(DocumentEvent::Import(iri("urn:next")))
    );
    assert!(bytes_read.get() <= ManchesterReader::<Metered<'_>>::READ_AHEAD_BYTES);
}
