//! Documents made to exhaust or confuse the reader end in a typed error.

mod outcome;

use outcome::{EVERYTHING, Outcome, same_outcome, size};
use owl_manchester_codec::{DocumentEvent, DocumentLimits};

const HEAD: &str = "Prefix: : <urn:e:> Ontology:\n";

fn limits() -> DocumentLimits {
    DocumentLimits {
        token_bytes: size(256),
        prefixes: 40,
    }
}

async fn read(document: impl AsRef<[u8]>) -> Outcome {
    same_outcome(document.as_ref(), limits(), |reader| {
        reader.with_axiom_operand_limit(size(256))
    })
    .await
}

async fn error(document: impl AsRef<[u8]>) -> String {
    read(document).await.failure.expect("an error").0
}

#[tokio::test]
async fn nesting_is_limited() {
    for (open, nested, limit) in [
        ("Class: A SubClassOf: ", "(", "InputLimit"),
        ("Class: A SubClassOf: ", "not (", "InputLimit"),
        ("Class: A SubClassOf: ", "p some ", "InputLimit"),
        ("Datatype: D EquivalentTo: ", "not (", "InputLimit"),
        ("", "Annotations: ", "AnnotationDepthLimit"),
        (
            "Class: A SubClassOf: ",
            "Annotations: ",
            "AnnotationDepthLimit",
        ),
        (
            "Individual: i Facts: ",
            "Annotations: ",
            "AnnotationDepthLimit",
        ),
    ] {
        let document = format!("{HEAD}{open}{}", nested.repeat(100_000));
        let seen = error(document).await;
        assert!(seen.contains(limit), "{seen} for {open}{nested}");
    }
    for (open, close) in [
        ("(", ")"),
        ("not (", ")"),
        ("p only ", ""),
        ("p min 1 ", ""),
    ] {
        let nested = format!("{}B{}", open.repeat(40), close.repeat(40));
        let seen = error(format!("{HEAD}Class: A SubClassOf: {nested}")).await;
        assert!(seen.contains("DepthLimit"), "{seen} for {open}");
    }
}

#[tokio::test]
async fn lists_are_limited() {
    for (open, item, limit) in [
        ("EquivalentClasses: ", "A, ", "AxiomOperandLimit"),
        ("Class: A DisjointUnionOf: ", "B, ", "AxiomOperandLimit"),
        ("Class: A HasKey: ", "p ", "AxiomOperandLimit"),
        (
            "ObjectProperty: p SubPropertyChain: ",
            "p o ",
            "AxiomOperandLimit",
        ),
        ("EquivalentProperties: ", "p, ", "AxiomOperandLimit"),
        ("SameIndividual: ", "i, ", "AxiomOperandLimit"),
        (
            "Class: A SubClassOf: Annotations: ",
            ":a 1, ",
            "AxiomOperandLimit",
        ),
        ("Annotations: Annotations: ", ":a 1, ", "AxiomOperandLimit"),
        ("Class: A SubClassOf: {", "i, ", "InputLimit"),
        ("Class: A SubClassOf: A", " and A", "InputLimit"),
        ("Datatype: D EquivalentTo: {", "1, ", "InputLimit"),
        ("Datatype: D EquivalentTo: D[", "< 1, ", "InputLimit"),
    ] {
        let seen = error(format!("{HEAD}{open}{}", item.repeat(5000))).await;
        assert!(seen.contains(limit), "{seen} for {open}");
    }
}

#[tokio::test]
async fn long_tokens_are_limited() {
    let long = "x".repeat(100_000);
    for token in [
        format!("<{long}"),
        format!("\"{long}"),
        format!("\"{}", "\\\"".repeat(50_000)),
        format!("#{long}"),
        long.clone(),
        format!(":{long}"),
        format!("_:{long}"),
        format!("_:a{}", ".".repeat(100_000)),
        format!("{long}:"),
        "9".repeat(100_000),
    ] {
        for clause in ["Annotations: :m", "SubClassOf: p some"] {
            let seen = error(format!("{HEAD}Class: A {clause} {token}")).await;
            assert!(
                seen.starts_with("TokenLimit { limit: 256"),
                "{seen} for {}",
                &token[..9]
            );
        }
    }
}

#[tokio::test]
async fn numbers_read_alike_in_all_reads() {
    for number in [
        "-1.0E3F", "+1F", ".5f", "-.5e-3F", "1.5f", "-1", "+1.5", "0", "1E3F",
    ] {
        for next in [" ", ",", "\n", "#c\n", ""] {
            let seen = read(format!("{HEAD}Class: A Annotations: :m {number}{next}")).await;
            // Only a comma makes the reader expect more.
            assert_eq!(seen.failure.is_some(), next == ",", "{number}{next}");
            assert!(format!("{:?}", seen.events[3]).contains("Literal"));
        }
    }
}

#[tokio::test]
async fn names_in_a_document_of_many_prefixes_expand_alike() {
    let declare: String = (0..41)
        .map(|index| format!("Prefix: p{index}: <urn:{index}:>\n"))
        .collect();
    let seen = error(&declare).await;
    assert!(seen.starts_with("PrefixLimit { limit: 40"), "{seen}");
    // The table changes to hashed lookup on the way to the limit.
    for count in [27, 28, 29, 30, 40] {
        let end = declare.match_indices('\n').nth(count - 1).unwrap().0;
        let head = format!("{}\nOntology:\n", &declare[..end]);
        let uses: String = (0..count)
            .map(|index| format!("Class: p{index}:a "))
            .collect();
        let seen = read(format!("{head}{uses}Class: owl:Thing")).await;
        assert_eq!(seen.failure, None);
        for index in 0..count {
            let axiom = format!("{:?}", seen.events[count + 1 + index]);
            assert!(axiom.contains(&format!("path: \"{index}:a\"")), "{axiom}");
        }
        let seen = error(format!("{head}Class: zz:a")).await;
        assert!(seen.starts_with("UnknownPrefix"), "{seen}");
    }
}

#[tokio::test]
async fn an_event_is_limited_after_expansion() {
    let head = format!("Prefix: : <urn:{}:> Ontology:\n", "n".repeat(200));
    // Each name takes 206 bytes and the structure around it, 256.
    let fits = "Class: a SubClassOf: b\n";
    for (clause, reads) in [
        ("SubClassOf: b or c", true),
        ("SubClassOf: {b, c, d, e, f}", false),
        ("SubClassOf: b or c or d or e or f", false),
        ("SubClassOf: ((((((((b))))))))", false),
        ("SubClassOf: Annotations: b c, b c, b c d", false),
        ("Annotations: b c, b c, b c", true),
        ("Annotations: Annotations: b c, b c b c", false),
        ("DisjointUnionOf: b, c, d, e, f", false),
        ("HasKey: b c g h i", false),
        ("SubClassOf: p value _:b", true),
    ] {
        // Every event has the limit to itself.
        let document = format!("{head}{}Class: a {clause}", fits.repeat(50));
        let seen = same_outcome(document.as_bytes(), limits(), |reader| {
            reader.with_event_bytes_limit(size(1800))
        })
        .await;
        let limited = seen.failure.as_ref().map(|(error, _)| error.as_str());
        let limited = limited.map(|error| error.starts_with("EventLimit { limit: 1800"));
        assert_eq!(limited, (!reads).then_some(true), "{:?}", seen.failure);
    }
}

#[tokio::test]
async fn a_document_cut_off_anywhere_ends_early() {
    let whole = read(EVERYTHING).await;
    assert_eq!(whole.failure, None);
    assert_eq!(whole.events.last(), Some(&DocumentEvent::End));
    for length in 0..EVERYTHING.len() {
        // A Manchester document has no closing token, so many cuts leave a
        // shorter document.
        let seen = read(&EVERYTHING.as_bytes()[..length]).await;
        assert!(seen.events.len() <= whole.events.len(), "{length}");
    }
}

/// A fixed sequence of pseudo-random numbers (xorshift64).
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % limit as u64).unwrap()
    }
}

#[tokio::test]
async fn mutated_documents_never_panic_and_fail_alike_in_all_reads() {
    const BYTES: &[u8] = b"()<>[]{},\"\\#:_=^@.-+ \n\r\taZ09\0\x7f\x80\xc3\xa9\xe2\xf0\xff";
    let mut numbers = Numbers(0x9e37_79b9_7f4a_7c15);
    let mut failed = 0;
    for _ in 0..1500 {
        let mut document = EVERYTHING.as_bytes().to_vec();
        for _ in 0..=numbers.below(3) {
            let at = numbers.below(document.len());
            let byte = BYTES[numbers.below(BYTES.len())];
            match numbers.below(4) {
                0 => document[at] = byte,
                1 => document.insert(at, byte),
                2 => drop(document.remove(at)),
                _ => {
                    let end = (at + numbers.below(60)).min(document.len());
                    let piece = document[at..end].to_vec();
                    let to = numbers.below(document.len());
                    document.splice(to..to, piece);
                }
            }
        }
        failed += usize::from(read(document).await.failure.is_some());
    }
    assert!(failed > 750, "{failed}");
}
