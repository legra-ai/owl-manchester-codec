//! Where each event starts, whatever the reads of the source.

mod outcome;

use outcome::{EVERYTHING, Pieces, reader, size};
use owl_manchester_codec::{
    DocumentEvent, DocumentLimits, DocumentPosition, ManchesterReader, MemoryBudget,
};

fn limits() -> DocumentLimits {
    DocumentLimits {
        token_bytes: size(1 << 16),
        prefixes: 8,
    }
}

/// The place of every event, asked for after each `step`th of them. Asking
/// twice makes no difference.
async fn positions(mut reader: ManchesterReader<Pieces<'_>>, step: usize) -> Vec<DocumentPosition> {
    assert_eq!(reader.event_position(), None);
    let mut positions = Vec::new();
    let mut events = 0;
    while reader.next_event().await.unwrap().is_some() {
        events += 1;
        if events % step == 0 {
            let position = reader.event_position().unwrap();
            assert_eq!(reader.event_position(), Some(position));
            positions.push(position);
        }
    }
    if step == 1 {
        assert_eq!(reader.event_position(), positions.last().copied());
    }
    positions
}

/// The places of the events of `document`, however it is delivered.
async fn same_positions(document: &str) -> Vec<DocumentPosition> {
    let document = document.as_bytes();
    let whole = positions(reader(document, usize::MAX, limits()), 1).await;
    for budget in [512, 1 << 20] {
        for pieces in [1, 7, 64, usize::MAX] {
            let reader = || {
                reader(document, pieces, limits())
                    .with_memory_budget(MemoryBudget::new(budget))
                    .unwrap()
            };
            let context = format!("reads of {pieces}, budget {budget}");
            assert_eq!(positions(reader(), 1).await, whole, "{context}");
            let commented = reader().with_comments(size(1 << 20));
            assert_eq!(positions(commented, 1).await, whole, "{context}");
            let thirds: Vec<_> = whole.iter().copied().skip(2).step_by(3).collect();
            assert_eq!(positions(reader(), 3).await, thirds, "{context}");
        }
    }
    whole
}

/// Checks that an event starts at every `§` of `marked`, and no other does.
async fn start_at_marks(marked: &str) {
    let mut expected = Vec::new();
    let mut document = String::new();
    for (index, piece) in marked.split('§').enumerate() {
        if index > 0 {
            expected.push(DocumentPosition::START.after(document.as_bytes()));
        }
        document.push_str(piece);
    }
    assert_eq!(same_positions(&document).await, expected, "{document}");
}

/// The first item of a clause starts at the keyword, the others at the item.
#[tokio::test]
async fn an_event_starts_at_its_keyword_or_item() {
    start_at_marks(
        "# top\r\n§Prefix: : <urn:e:>\r\n\n  §Ontology: <urn:o>\n# é\n§Import: <urn:i>\n\
         §Annotations: rdfs:label \"two\nlines\", # beside\n\n §Annotations: rdfs:label \"x\"\n\
         rdfs:comment \"é\" §Class: A\n  §SubClassOf: # within\n B,§C\n , # é\n\n# above\n \
         §Annotations: :m 1,\n :m 2 p some\n (B or\n C)\n\n\n  # above\n §EquivalentTo: B\n\
         §Individual:\n i §Types: A,\n §not A\n§SameIndividual: i,\n j\n# end\n§",
    )
    .await;
    // An individual without a name has no event of its own.
    start_at_marks("§Ontology: Individual: _:x\n §Types: <urn:A>§").await;
    start_at_marks("\u{feff}§Ontology:§").await;
}

/// Every construct, each event marked by hand.
#[tokio::test]
async fn every_construct_has_its_place() {
    let marked = include_str!("outcome/everything.marked.omn");
    assert_eq!(marked.replace('§', ""), EVERYTHING);
    start_at_marks(marked).await;
}

/// Events that start in, before and behind an input buffer, behind operands,
/// literals and comments that are longer than several of them.
#[tokio::test]
async fn long_and_short_events() {
    let short = "§Class: A\n §SubClassOf: B,\n§p some B\n".repeat(200);
    let text = "a text of\nseveral lines ".repeat(1000);
    let comments = "# é\n\n".repeat(1000);
    // What follows an operand counts for its limit.
    let few = "# é\n\n".repeat(200);
    let operand = "\n".repeat(700);
    start_at_marks(&format!(
        "§Prefix: : <urn:e:> §Ontology: {comments}{short}{few}§Class: C §Annotations: \
         :m \"{text}\",{comments}§:m 1 §SubClassOf: p some{operand} B,{operand} §B{operand}\n\
         §Class: D{comments}{short}{few}§"
    ))
    .await;
}

#[tokio::test]
async fn a_reader_that_failed_has_no_event() {
    let document = "Ontology:\nClass: <urn:a>\nNoSuch: <urn:a>";
    let mut reader = reader(document.as_bytes(), 7, limits());
    for line in 1..=2 {
        let event = reader.next_event().await.unwrap();
        assert!(!matches!(event, None | Some(DocumentEvent::End)));
        assert_eq!(reader.event_position().unwrap().line().get(), line);
    }
    assert!(reader.next_event().await.is_err());
    assert_eq!(reader.event_position(), None);
}
