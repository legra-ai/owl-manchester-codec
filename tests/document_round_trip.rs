//! Every axiom kind the reader supports survives a document round trip.

mod support;

use std::collections::BTreeSet;

use owl_structural_model::AxiomKind;
use support::{DataProperties, kinds};

const DATA: DataProperties = DataProperties(&["age", "years", "measure", "name"]);

const COVERAGE: &str = r#"Prefix: : <urn:ex#>
Prefix: rdfs: <http://www.w3.org/2000/01/rdf-schema#>
Ontology: <urn:ex> <urn:ex:v1>
Import: <urn:other>
Annotations: Annotations: rdfs:comment "nested" rdfs:label "Ontology"@en,
    rdfs:seeAlso _:note, rdfs:comment "quote \" and \\ slash"
AnnotationProperty: note
    Annotations: rdfs:label "note"
    Domain: Annotations: rdfs:comment "d" Person
    Range: integer
    SubPropertyOf: rdfs:comment
Datatype: Age
    EquivalentTo: Annotations: rdfs:comment "age" integer[>= 0, < 150]
Datatype: Code
    Annotations: rdfs:label "code"
    EquivalentTo: {"a", "b"^^xsd:string, "c"@en, 1, 2.5} or not (xsd:boolean and xsd:string)
ObjectProperty: knows
    Characteristics: Functional, InverseFunctional, Reflexive, Irreflexive, Symmetric,
        Asymmetric, Annotations: rdfs:comment "t" Transitive
    Domain: Person
    Range: Annotations: rdfs:comment "r" Person or Agent
    SubPropertyOf: inverse knows
    EquivalentTo: Annotations: rdfs:comment "e" friendOf
    DisjointWith: hates
    InverseOf: knownBy
    SubPropertyChain: Annotations: rdfs:comment "c" knows o inverse knows o hates
DataProperty: age
    Characteristics: Annotations: rdfs:comment "f" Functional
    Domain: Person
    Range: Age, integer[> 0]
    SubPropertyOf: measure
    EquivalentTo: years
    DisjointWith: Annotations: rdfs:comment "n" name
Class: Person
    Annotations: Annotations: rdfs:comment "why" rdfs:label "Person"
    SubClassOf: Annotations: rdfs:comment "s", rdfs:seeAlso <urn:x> Agent,
        knows some (Person and not {alice, _:b1}), age only Age, knows min 2,
        knows exactly 1 Person, age max 3 integer, knows Self, knows value bob,
        age value 7, inverse knows only Agent
    EquivalentTo: Human
    DisjointWith: Rock
    DisjointUnionOf: Annotations: rdfs:comment "u" Child, Adult, knows some Agent
    HasKey: Annotations: rdfs:comment "k" knows inverse knownBy age
Individual: alice
    Annotations: rdfs:label "Alice", rdfs:seeAlso _:b1
    Types: Annotations: rdfs:comment "t" Person, age value 30
    Facts: Annotations: Annotations: rdfs:comment "deep" rdfs:comment "f" knows bob,
        not knows carol, age 30, not age "31"^^xsd:integer, knows _:b1, name "Al"@en-GB
    SameAs: Annotations: rdfs:comment "same" alicia
    DifferentFrom: bob, _:b1
Individual: _:b1
    Annotations: rdfs:comment "anonymous"
    Types: Person
    Facts: knows alice, not age 3
    SameAs: _:b2
EquivalentClasses: Annotations: rdfs:comment "m" Human, Person, Agent
DisjointClasses: Rock, Person and Agent
EquivalentProperties: Annotations: rdfs:comment "p" knows, friendOf, inverse knownBy
DisjointProperties: age, name
EquivalentProperties: years, measure
DisjointProperties: knows, hates
SameIndividual: Annotations: rdfs:comment "si" alice, alicia, _:b1
DifferentIndividuals: alice, bob, carol
Class: Person
    HasKey: age
"#;

#[tokio::test]
async fn coverage_document_round_trips_every_axiom_kind() {
    let (events, written) = DATA.round_trip(COVERAGE).await;
    let all: BTreeSet<_> = AxiomKind::ALL
        .iter()
        .map(|kind| kind.functional_syntax_production())
        .collect();
    assert_eq!(kinds(&events), all);
    // Binary relations stay clauses of the frame they were read from.
    assert!(written.contains("    SameAs: Annotations: "));
    assert!(written.contains("\nEquivalentProperties: <urn:ex#years>, <urn:ex#measure>\n"));
    assert!(written.contains("\nIndividual: _:b1\n"));
}
