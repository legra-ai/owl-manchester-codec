//! An annotation of a class after a clause that the OWL API ends them with.

mod support;

use std::collections::HashSet;

use owl_manchester_codec::DocumentEvent;
use owl_structural_model::Axiom;
use support::DataProperties;

const DATA: DataProperties = DataProperties(&["d"]);

const HEAD: &str = "Prefix: : <http://e.x/>\nOntology:\n";

fn axioms(events: &[DocumentEvent]) -> Vec<Axiom> {
    let axioms = events.iter().filter_map(|event| match event {
        DocumentEvent::Axiom(axiom) => Some(axiom.as_ref().clone()),
        _ => None,
    });
    axioms.collect()
}

/// `body` as it is written. It reads back as the same axioms, and `extra` more
/// declarations of a class that has one already.
async fn written(body: &str, extra: usize) -> String {
    let events = DATA.read(&format!("{HEAD}{body}")).await;
    let text = support::write(&events).await;
    let (before, after) = (axioms(&events), axioms(&DATA.read(&text).await));
    let other = |all: &[Axiom]| -> Vec<Axiom> {
        let is_other = |axiom: &&Axiom| !matches!(axiom, Axiom::Declaration { .. });
        all.iter().filter(is_other).cloned().collect()
    };
    assert_eq!(other(&before), other(&after), "{text}");
    let set = |all: &[Axiom]| all.iter().cloned().collect::<HashSet<_>>();
    assert_eq!(set(&before), set(&after), "{text}");
    assert_eq!(after.len(), before.len() + extra, "{text}");
    text.strip_prefix(HEAD).unwrap().to_owned()
}

#[tokio::test]
async fn it_starts_the_frame_again() {
    for clause in [
        "SubClassOf: :B",
        "EquivalentTo: :B",
        "DisjointWith: :B",
        "HasKey: :p",
    ] {
        let body = format!("\nClass: :A\n    {clause}\n    Annotations: :n \"a\"\n");
        let expected =
            format!("\nClass: :A\n    {clause}\n\nClass: :A\n    Annotations: :n \"a\"\n");
        assert_eq!(written(&body, 1).await, expected);
        // The second time nothing changes.
        assert_eq!(written(&expected, 0).await, expected);
    }
}

#[tokio::test]
async fn axioms_and_annotations_can_alternate() {
    let body = "
Class: :A
    SubClassOf: :B
    Annotations: :n \"a\"
    Annotations: :n \"b\"
    SubClassOf: :C
    Annotations: :n \"c\"
    DisjointWith: :D
    EquivalentTo: :E
    Annotations: :n \"d\"
";
    let expected = "
Class: :A
    SubClassOf: :B

Class: :A
    Annotations: :n \"a\"
    Annotations: :n \"b\"
    SubClassOf: :C

Class: :A
    Annotations: :n \"c\"
    DisjointWith: :D
    EquivalentTo: :E

Class: :A
    Annotations: :n \"d\"
";
    assert_eq!(written(body, 3).await, expected);
}

/// The OWL API reads these.
#[tokio::test]
async fn elsewhere_one_frame_is_enough() {
    let body = "
Class: :A
    Annotations: :n \"a\"
    DisjointUnionOf: :B, :C
    Annotations: :n \"b\"
    SubClassOf: Annotations: :n \"c\" :B
    SubClassOf: :C

ObjectProperty: :p
    Domain: :A
    Annotations: :n \"a\"
    SubPropertyOf: :q
    EquivalentTo: :q
    DisjointWith: :q
    Annotations: :n \"b\"

DataProperty: :d
    SubPropertyOf: :d
    Annotations: :n \"a\"

AnnotationProperty: :n
    SubPropertyOf: :m
    Annotations: :n \"a\"

Datatype: :T
    EquivalentTo: xsd:string
    Annotations: :n \"a\"

Individual: :i
    Types: :A
    Facts: :p :i
    SameAs: :j
    Annotations: :n \"a\"
";
    assert_eq!(written(body, 0).await, body);
}
