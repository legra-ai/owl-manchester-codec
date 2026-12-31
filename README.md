# owl-manchester-codec

`parse_class_expression` parses one bounded UTF-8 editor field into an
`owl-structural-model` class expression. This slice supports named classes,
grouping, Boolean `not`, `and` and `or`, object restrictions on named or
inverse properties (`inverse p`, or `inverse (p)` as the OWL API writes it), data restrictions on named properties, and individual
enumerations in braces.
Object and data properties support `some`, `only`, `min`, `max`, `exactly`
and `value`. `Self` applies to object properties.
`parse_class_expression_with_scope` also accepts anonymous individual
labels in these operands. Reuse the supplied scope across fields from one
document and use a distinct scope for each independent document.
Cardinalities accept nonnegative decimal integers without leading zeros, with
no machine-integer cutoff. An omitted cardinality filler means `owl:Thing`
for object properties and `rdfs:Literal` for data properties.
Restriction fillers bind more tightly than `and`, which binds more tightly
than `or`. A named class followed by `that` forms an intersection with
one or more restrictions, each optionally negated.

The caller supplies its name resolution context and confirms class,
property, datatype and named individual roles. When an operator permits
an object or data property, the resolver must confirm exactly one role before
the parser reads the filler. Bare names use the caller's default prefix.
A resolver confirms full IRIs and expansions of the four fixed OWL 2
prefixes without changing their identity. The parser enforces
source byte, resolved IRI byte, and nesting limits, and reports errors at
byte offsets.

The supported syntax follows the [2012 Manchester description grammar](https://www.w3.org/TR/2012/NOTE-owl2-manchester-syntax-20121211/#Descriptions)
and its [SPARQL 1.0 names](https://www.w3.org/TR/2008/REC-rdf-sparql-query-20080115/#rPNAME_LN).
`render_class_expression` writes the same class-expression forms to
a bounded UTF-8 editor field. It uses full IRIs and preserves structural
grouping and operand occurrences. It omits the default filler for unqualified
cardinalities. To render an anonymous individual, pass its document scope.
`render_individual_fact` writes one unannotated positive or negative
object or data property assertion as an `Individual:` frame with a single
`Facts:` entry. Subjects and object targets may be named or scoped anonymous
individuals; the reader parses the output back to the same axiom.
Manchester data quantifiers take one property. The renderer refuses
structural OWL data quantifiers with multiple properties.

`parse_data_range` and `render_data_range` handle standalone Manchester
data ranges with named datatypes, grouping, complement, intersection and
union, plus literal enumerations in braces. Enumerations support quoted,
typed, language-tagged, numeric and [boolean](#booleans-without-quotes)
literals. The renderer preserves their lexical values and writes numeric values as typed literals. The parser expands
`integer`, `decimal`, `float` and `string` to
their fixed XSD IRIs and asks the resolver to confirm `NameRole::Datatype`.
The renderer writes full IRIs. Bracketed datatype restrictions support all
nine Manchester facet spellings and preserve their exact literal values.
Facet applicability and lexical or value-space validation belong to OWL
validation.

## Streaming ontology documents

`ManchesterReader` reads prefixes, the ontology IRI and optional version IRI,
and import IRIs from a Tokio async source. Each call returns one event with
bounded read-ahead, token and prefix storage. It accepts anonymous headers,
uses the document's default prefix for bare names, and protects the
predefined OWL prefixes. Prefix declarations and prefixed-name expansion use
the `iri-namespace` prefix map with OWL 2's SPARQL 1.0 `PN_LOCAL` grammar. Import events contain identifiers for the caller
to resolve. After imports, the reader streams ontology annotations with IRI,
quoted, language-tagged, typed and numeric values. It preserves literal
lexical forms, expanding numeric shorthand to the corresponding XSD datatype.
The [Manchester annotation target grammar](https://www.w3.org/TR/2012/NOTE-owl2-manchester-syntax-20121211/#Ontologies_and_Annotations)
also allows anonymous individuals. Pass a caller-owned document scope with
`with_blank_scope` or `with_class_expressions` to enable those values in
ontology, frame and fact annotations. Leading `Annotations:` can decorate
those annotations recursively. Each annotation tree, or entire annotation
list on one fact, shares the configured axiom operand budget. Nesting has
a separate limit, by default of 64 levels.

The reader streams declaration axioms for each named class,
datatype, object property, data property, annotation property and individual
frame. It emits each declaration as soon as its frame name is read.
`Annotations:` lists in named frames stream annotation assertions
about the current entity. Datatype frames stream an
`EquivalentTo:` datatype definition with one range. Named datatypes work by
default. Enable complex data ranges with `with_class_expressions`, using the
same bounded parser as data property ranges. Frame annotations may precede
or follow the definition.
Annotation property frames also support
`Domain:`, `Range:` and `SubPropertyOf:` lists with IRI operands. A `Range:`
operand may be a datatype keyword such as `integer`. Object property domains and ranges
and data property domains use class descriptions. Data property ranges
use data ranges. These property clauses stream one axiom per operand and
support complex operands under the same configuration as class frames.
Object and data property frames also stream `SubPropertyOf:`,
`EquivalentTo:`, `DisjointWith:` and `Characteristics:` clauses. Object
property frames additionally support `InverseOf:` and ordered
`SubPropertyChain:` clauses. Each property chain has at least two members
and uses the same whole-axiom operand budget as class lists and keys.

Named and scoped anonymous individual frames stream `Types:`, `SameAs:`, and
`DifferentFrom:` one axiom per operand. `Types:` uses the same class
expression configuration as class frames. Standalone `SameIndividual:` and
`DifferentIndividuals:` collect one bounded list of at least two
individuals and emit a single axiom. When a document scope is supplied,
individual relations also accept anonymous operands. `Facts:` streams positive and negative
assertions with named individual, scoped anonymous individual or literal
targets. It uses the existing token
and expanded IRI limits. Each fact can carry an `Annotations:` list bounded by the configured axiom operand limit. The reader emits no declaration for an anonymous frame, in accordance with
the [Manchester frame mapping](https://www.w3.org/TR/2012/NOTE-owl2-manchester-syntax-20121211/#Formal_Description_for_Mapping_to_OWL_2_Functional-Style_Syntax).

Class-frame `SubClassOf:`, `EquivalentTo:` and `DisjointWith:` clauses
stream one axiom per operand. By default the reader accepts
named operands. Enable complex operands with `with_class_expressions`,
which uses the editor expression parser on one bounded source span at a
time. Document prefixes resolve the names. The caller supplies object and
data property roles and may supply a blank-node scope. A top-level comma,
the next clause or frame keyword, or EOF establishes the operand boundary.
`DisjointUnionOf:`, `EquivalentClasses:` and `DisjointClasses:` instead
emit one axiom after reading the entire list. Each list needs at least two
operands and defaults to a budget of 262,144 operands. Override that budget with
`with_axiom_operand_limit`. With the property resolver enabled, `HasKey:`
uses that same budget and emits one axiom for a nonempty property list.
The resolver separates named data properties from named and inverse object
properties. Key properties are written in the document without commas.
With the property resolver enabled, `EquivalentProperties:` and
`DisjointProperties:` emit one object or data property axiom for a list of
at least two properties that all resolve to the same role, under the same
budget. Without the resolver they return a typed unsupported error.

Every operand of a frame clause list may start with its own `Annotations:`
list, and the reader emits that operand's axiom with those annotations.
Lists that emit one axiom, such as `DisjointUnionOf:`, `HasKey:`,
`SubPropertyChain:` and the miscellaneous axioms, accept annotations only
before their first operand and apply them to the axiom. Nested annotations
and anonymous individual values follow the ontology annotation rules. Require the final `End` event before accepting a complete
document.

### Object or data property

`p some x` does not tell whether `p` is an object or a data property, and the
frame that declares `p` can come later. So `with_class_expressions` takes a
resolver. For a document that is not known yet,
`ManchesterReader::declared_properties` finds the properties in a first pass, and
`with_declared_properties` uses them in the second:

```rust
use std::num::NonZeroUsize;

use owl_manchester_codec::{DocumentLimits, Limits, ManchesterReader, ReadFailure};
use tokio::io::AsyncRead;

/// `first` and `second` give the same document.
async fn whole_document<R: AsyncRead + Unpin>(
    first: R,
    second: R,
    limits: DocumentLimits,
    expressions: Limits,
    held_bytes: NonZeroUsize,
) -> Result<ManchesterReader<R>, ReadFailure> {
    let declared = ManchesterReader::new(first, limits)
        .declared_properties(held_bytes)
        .await?;
    Ok(ManchesterReader::new(second, limits).with_declared_properties(expressions, None, declared))
}
```

It holds only the IRIs of the declared properties, up to the limit that you
give. A program that also needs the name, version and imports of the ontology and
all entities that it declares, such as an ontology pool, calls
`ManchesterReader::summary` instead: one pass gives everything as a
`DocumentSummary`, and its declarations also do for `with_declared_properties`. Properties of imported ontologies are not in the document: add them with
`DeclarationFacts::declare`, or let the reader ask for the ones that the document
uses with `with_declaration_context`. That takes any `DeclarationContext`, such as
an ontology pool or a store, and waits for its answer:

```rust
use owl_manchester_codec::{DeclarationContext, DeclarationFacts, Limits, ManchesterReader};
use tokio::io::AsyncRead;

fn with_imports<R: AsyncRead + Unpin>(
    reader: ManchesterReader<R>,
    expressions: Limits,
    declared: DeclarationFacts,
    imports: impl DeclarationContext + 'static,
) -> ManchesterReader<R> {
    reader
        .with_declared_properties(expressions, None, declared)
        .with_declaration_context(imports)
}
```

A property that is declared nowhere is an error with its place either way. A
reader without a resolver refuses such expressions with a typed error.

The error has the name: `UnresolvedProperty { property, offset }`, with the full
IRI as `property.iri()`. The text of the error has it too, but of a name with
more than 160 characters only the first 100 and the last 60:

```text
unresolved object or data property <http://example.org/weight>
```

Some faults have an error that says what to write, and points at the place
itself, such as the bracket or the backslash:

```text
`[` is not allowed in an IRI here; write `%5B`
`\n` is not allowed in a string; only `\"` and `\\` are allowed
`o` is a keyword; for a name, write `:o`
```

### Booleans without quotes

The reader and the expression parsers deviate from the W3C grammar in one
point that changes what a document says. The OWL API writes booleans without
quotes:

```text
Annotations: owl:deprecated true
```

The grammar has no such literal. By the grammar this is a name in the default
namespace, for example `<http://example.org/true>`, and the ontology would
change without notice. So where a literal can stand, `true` and `false` are
`xsd:boolean` literals: as the value of an annotation or a data property
fact, after `value` with a data property, in an enumeration of a data range
and as the value of a facet. Where only a name can stand they stay names.
That is also so for the fact of a property that the resolver of
`with_class_expressions` knows as an object property and not as a data
property.

An individual or annotation value with such a name is read when it is written
as `:true` or as a full IRI. The writer writes it so, and a boolean with quotes
and its datatype, so every reader understands both the same way.

### Forms that the OWL API writes

The OWL API, and so Protégé and ROBOT, writes four forms that are not in the
W3C grammar:

| Form | Example | Axiom |
| --- | --- | --- |
| Commas in a key | `HasKey: p, q` | the same as `HasKey: p q` |
| A class expression after `Class:` | `Class: p some A SubClassOf: B` | `SubClassOf(ObjectSomeValuesFrom(p A) B)` |
| An inverse property after `ObjectProperty:` | `ObjectProperty: inverse (p) Domain: A` | `ObjectPropertyDomain(ObjectInverseOf(p) A)` |
| Annotations before the name | `Class: Annotations: rdfs:label "a" A` | `Declaration(Annotation(rdfs:label "a") Class(A))` |

By default each is an error that names the form. `with_owl_api_forms` reads them
and reports each one as a `Deviation`, with its place and the entity of the frame,
so that a program can warn about a document that other tools may refuse. The OWL
API itself cannot read a key without commas
([#1191](https://github.com/owlcs/owlapi/issues/1191)) or its own frame about an
inverse property ([#1192](https://github.com/owlcs/owlapi/issues/1192)):

```rust
use owl_manchester_codec::ManchesterReader;
use tokio::io::AsyncRead;

fn lenient<R: AsyncRead + Unpin>(reader: ManchesterReader<R>) -> ManchesterReader<R> {
    reader.with_owl_api_forms(|form| {
        eprintln!("{}: {:?} is not in the W3C grammar", form.position, form.construct);
    })
}
```

A frame about an expression or an inverse property declares nothing. The
expression can have `SubClassOf:`, `EquivalentTo:`, `DisjointWith:` and `HasKey:`,
and needs the property roles as other expressions do. Set the forms for the first
pass too. A key has commas between all its properties or none. The writer writes
only what is in the grammar, unless it is [asked for these
forms](#writing-the-forms-of-the-owl-api).

`Rule:`, `ValuePartition:`, `SuperClassOf:`, `SuperPropertyOf:` and `Individuals:`
are keywords of the OWL API that this crate does not read. They are errors that
name the keyword, in the first pass too. If a document declares a prefix with such
a name, `Rule:x` is a name as always; the prefix alone, `Rule:`, is an error that
says so, because it can mean both. No W3C document is lost by that: an
abbreviated IRI there is a `PNAME_LN` of SPARQL, with something after the colon.

### `rdf:PlainLiteral`

Other tools write a literal also with the datatype `rdf:PlainLiteral`, and then its language is in
the text. The reader gives the literal that it stands for, so that `"tea"@en` is one literal,
however it was written:

| Written | Literal |
| --- | --- |
| `"tea@en"^^rdf:PlainLiteral` | `"tea"@en` |
| `"tea@"^^rdf:PlainLiteral` | `"tea"` |
| `"tea"^^rdf:PlainLiteral` | `"tea"` |
| `"jane.doe@example.com"^^rdf:PlainLiteral` | `"jane.doe@example.com"` |

The writer never writes this datatype for a literal. The datatype itself, such as the range of a
property, stays. By its
[specification](https://www.w3.org/TR/rdf-plain-literal/#Definition_of_the_rdf:PlainLiteral_Datatype)
each text has an `@`, and a language tag or nothing after the last one. So the last two rows are
not valid. The reader accepts them because programs write them.

`"jane@home"^^rdf:PlainLiteral` is `"jane"@home`, because `home` is a well-formed language tag.
The OWL API also splits the address, into `jane.doe` in the language `example.com`. This reader does
not, on purpose: that is no language tag.

### Memory

`ManchesterReader::with_memory_budget` sets how many bytes the reader's input
buffer may take. The budget changes speed and memory, never which events are
read or when one is returned: an event is returned as soon as its bytes have
arrived, whatever the size of the buffer.

`MemoryBudget` and `MemoryBudgetError` come from
[`memory-budget`](https://docs.rs/memory-budget/latest/memory_budget/reader/),
which the other codecs share. The default is 8 KiB. The smallest budget is
512 bytes, and less is refused with `MemoryBudgetError`. A larger budget
starts at 8 KiB and doubles only while reads fill the buffer, so a slow
source never pays for it.

Time relative to the default, and peak heap, for a generated document of
5.7 MB (median of six hosted runners: Intel Xeon 8573C and 6975P-C, AMD EPYC
9V74 and 9V45, Neoverse-N2):

| Budget | Time, in memory | Time, `tokio::fs` | Peak heap, in memory | Peak heap, `tokio::fs` |
| ---: | ---: | ---: | ---: | ---: |
| 512 B | 1.01 | 2.1 | 5.2 KB | 6.0 KB |
| 1 KiB | 1.01 | 1.50 | 6.8 KB | 8.1 KB |
| 4 KiB | 1.00 | 1.08 | 11.9 KB | 16.0 KB |
| 8 KiB (default) | 1.00 | 1.00 | 16.0 KB | 24.2 KB |
| 16 KiB | 1.00 | 0.96 | 24.2 KB | 40.6 KB |
| 32 KiB | 0.99 | 0.94 | 40.6 KB | 73.4 KB |
| 64 KiB | 0.99 | 0.93 | 73.3 KB | 139 KB |
| 128 KiB | 1.00 | 0.92 | 139 KB | 270 KB |

In memory a larger buffer gains nothing. Every read of a `tokio::fs::File` is
a round trip to another thread, so there it pays, and the file holds a buffer
of the same size.

The budget is not a cap on the reader's heap. These parts depend on the
document and come on top of it:

| Memory | Limit |
| --- | --- |
| A token that crosses the end of the input buffer | `DocumentLimits::token_bytes` |
| The tokens of one class or data range operand | `Limits::input_bytes` |
| The prefix table, with the four standard prefixes | `DocumentLimits::prefixes` |
| The event being read | `with_event_bytes_limit`, `with_axiom_operand_limit` and the depth limits |

The tokens of an operand take about 64 bytes each on top of its text. A `Vec`
that grows may take twice what it holds, and more for the moment it moves.

`ManchesterReader::into_buffers` drops the source and all state of its
document and returns its `ReaderBuffers`; `ManchesterReader::with_buffers`
reads another document in them. Nothing of the earlier document carries over,
also when it failed or was abandoned; settings start at their defaults.

```rust
use owl_manchester_codec::{
    DocumentEvent, DocumentLimits, ManchesterReader, ReadFailure, ReaderBuffers,
};
use tokio::fs::File;

async fn count_axioms(files: Vec<File>, limits: DocumentLimits) -> Result<usize, ReadFailure> {
    let mut buffers = ReaderBuffers::new();
    let mut axioms = 0;
    for file in files {
        let mut reader = ManchesterReader::with_buffers(file, limits, buffers);
        while let Some(event) = reader.next_event().await? {
            axioms += usize::from(matches!(event, DocumentEvent::Axiom(_)));
        }
        buffers = reader.into_buffers();
    }
    Ok(axioms)
}
```

In memory, reuse saves about 3 % of the time for a document of 0.5 KB and
1 % at 0.5 to 3 KB. Through `tokio::fs`, opening and reading the file hides
it. There, reading a file known to be small with one `tokio::fs::read` and
parsing it from memory takes over a third less time.

## Comments

Comments are not part of an ontology. `ManchesterReader::comments` tells how
many the reader has passed and where the first one is, so that a program can
warn before it writes a document without them.

`ManchesterReader::with_comments` keeps them, and `take_comments` hands over
each one with its `CommentPlace`: at the top of the document, above an event,
within it, or beside it at the end of its line. Events have numbers, so a
comment can go along when a program changes the order of the axioms.
`Comment::is_detached` tells whether an empty line follows. `Comment::indent` and
`Comment::follows_empty_line` tell what is before it. An event is
returned as soon as the reader has seen its end, so a comment beside it can
come with the next event.

```rust
use std::num::NonZeroUsize;

use owl_manchester_codec::{
    CommentPlace, DocumentLimits, EventNumber, ManchesterReader, ReadFailure,
};

async fn comments() -> Result<(), ReadFailure> {
    let document = "Ontology: <urn:o>\n\n# People.\nClass: <urn:Person> # new\n";
    let size = |bytes| NonZeroUsize::new(bytes).expect("not zero");
    let limits = DocumentLimits { token_bytes: size(64 << 10), prefixes: 256 };
    let mut reader =
        ManchesterReader::new(document.as_bytes(), limits).with_comments(size(1 << 20));
    let mut places = Vec::new();
    while reader.next_event().await?.is_some() {
        for (place, comment) in reader.take_comments() {
            places.push((place, comment.text().to_owned()));
        }
    }
    let person = EventNumber::new(1);
    assert_eq!(
        places,
        [
            (CommentPlace::Above(person), " People.".to_owned()),
            (CommentPlace::Beside(person), " new".to_owned()),
        ]
    );
    Ok(())
}
```

`ManchesterWriter::write_commented` writes an event with the comments above and
beside it, and `write_comments` those of the document, before its first event
and after its last. They come back with the same text and place. Only a comment
within an event goes above it, because the place does not tell at which operand
it stood.

A comment ends with its line in this syntax, so one of several lines becomes as
many comments, and only one of a single line has room beside an event. The
others go above it. The syntax does not mark the end of an ontology, so a reader
takes the comments after `End` as those above it.

`write_empty_line` sets apart groups of axioms. It writes nothing where an empty
line is already, so a program can ask for one before every group.
There always is one before a frame.

## As a format for any program

A loader or a validator that takes any `OntologyFormat` of `owl-structural-model`
needs no codec of its own. With the feature `format`, `ManchesterFormat` is that format for
Manchester Syntax:

```toml
owl-manchester-codec = { version = "0.0", features = ["format"] }
```

It gives the header first and then the annotations and axioms as a stream with
back-pressure. An error has its line, and the error of this crate as its cause; a
document that is too large for the limits is an error of the kind `Limit`.

The syntax does not say whether `p some x` is about an object property or a data
property, so the document is read twice. The declarations of the imports, which
the program gives to `open`, tell the kinds of the properties that the document
does not declare. The [forms that the OWL API writes](#forms-that-the-owl-api-writes)
are read too.

## Untrusted input

The reader can be handed a document from an unknown sender, and the parse
functions a field from one. All input ends in a result or a typed error,
within these limits:

| Limit | Default | Set with |
| --- | --- | --- |
| Bytes of a token, a comment or an expanded IRI in a document | none, always given | `DocumentLimits::token_bytes` |
| Prefix declarations | none, always given | `DocumentLimits::prefixes` |
| Bytes of one event | 64 MiB, or four times `token_bytes` if that is more | `with_event_bytes_limit` |
| Operands of an axiom that holds its whole list, and annotations of one item | 262,144 | `with_axiom_operand_limit` |
| Bytes of the declared properties, in the first pass | none, always given | `declared_properties` |
| Bytes of the imports and all declared entities, in the first pass | none, always given | `summary` |
| Bytes of the answers of a declaration context | 1 MiB, and the properties of one event | fixed |
| Bytes of the comments that are kept | none, always given | `with_comments` |
| Nesting of annotations | 64 | `with_annotation_depth_limit`, on the reader and the writer; at most 256 |
| Source bytes, IRI bytes and nesting of a class expression or data range | none, always given; nesting at most 256 | `Limits` |
| Bytes of an expression read by a parse function | 64 MiB, or four times `Limits::iri_bytes` if that is more | fixed |
| Bytes, IRI bytes and nesting of rendered text | none, always given; nesting at most 256 | `RenderLimits` |

The event and expression limits count what has to be held, not what was sent:
a prefixed name counts with its namespace, so a few bytes that stand for a
long IRI count in full. Each name, literal and nested expression counts 256
bytes more for the structure around it. A server that reads many documents at
once should set a lower limit than the default.

The number of events has no limit, and neither has the length of the document:
limit the source for that. Text in an error, such as an unknown prefix, is at
most one token, or the full IRI of one name. Time is proportional to the length
of the document after expansion, also when it arrives a byte at a time.

`ReadFailure` is what the reader returns when it fails: the `ReadError`, and the
byte offset and line of the place it reports, whatever the reads of the source
were. Its text names both. `event_position` returns where the last event
starts, for a message about an axiom that could be read: at its keyword, or at
its item in a clause with several. For a parse function, `ParseError::offset`
returns the byte, and `DocumentPosition` finds its line.

The futures of `next_event` and `write_event` are `Send` for a source or sink
that is. Dropping one that was polled and is not ready loses a part of an
event, so every later call returns `Stopped`; no wrong data follows. The parse
and render functions do no I/O.

```rust
use std::num::NonZeroUsize;

use owl_manchester_codec::{DocumentEvent, DocumentLimits, ManchesterReader};
use tokio::io::{AsyncRead, AsyncReadExt};

async fn check_upload(upload: impl AsyncRead + Unpin + Send) -> Result<usize, String> {
    let size = |bytes| NonZeroUsize::new(bytes).expect("not zero");
    let limits = DocumentLimits { token_bytes: size(64 << 10), prefixes: 256 };
    let mut reader = ManchesterReader::new(upload.take(100 << 20), limits)
        .with_event_bytes_limit(size(4 << 20));
    let mut axioms = 0;
    loop {
        match reader.next_event().await {
            Ok(Some(event)) => axioms += usize::from(matches!(event, DocumentEvent::Axiom(_))),
            Ok(None) => return Ok(axioms),
            Err(failure) => return Err(failure.to_string()),
        }
    }
}
```

## Writing ontology documents

`ManchesterWriter` writes `DocumentEvent`s to a Tokio async sink. It consumes
the reader's event stream in order. Between events it keeps only the open frame
subject and the declared prefixes, so memory does not grow with the ontology.
`RenderLimits::output_bytes` bounds the text of one event. Prefix declarations
keep full namespace IRIs. The IRIs of the ontology, its version and its imports
are also written in full, as the OWL API does: `Import: <http://example.org/a>`.
Every other IRI is written as a prefixed name of the
longest declared namespace whose remaining local part is a SPARQL 1.0
`PN_LOCAL`, and as `<full IRI>` otherwise.

Some names are an exception, so that the OWL API, and so Protégé, can open the file:

```text
Class: ex:Teapot
    Annotations: rdfs:seeAlso <http://example.org/teapots>
    SubClassOf: owl:Thing
```

- An IRI as the value of an annotation, and in `Domain:` and `Range:` of an
  annotation property, is in full. The OWL API refuses `rdfs:seeAlso ex:teapots` if
  the file has no frame for `ex:teapots`.
- A name that OWL 2 itself defines, such as `owl:Thing` or `rdfs:label`, always has
  its standard prefix, also if the document does not declare it.

In most other places the OWL API refuses each name that has no frame. The writer
adds none, because a frame declares the entity. Declare the entity then, or use
another syntax for the OWL API.

The writer groups consecutive axioms by frame subject as they arrive. It does
not reorder or buffer axioms. A declaration starts a new frame. Any other axiom
continues the open frame when it has the same subject. Otherwise it starts a
new frame. Binary `EquivalentClasses`, `DisjointClasses`, property
equivalence and disjointness, and `SameIndividual` and `DifferentIndividuals`
become clauses of the open frame when one operand is its subject. Other
instances are written as miscellaneous axioms, which close the open frame.
Every clause holds one operand, so each axiom keeps its own annotations.
`DisjointUnionOf:`, `HasKey:`, `SubPropertyChain:` and miscellaneous axioms
place their annotations before the first operand.

The OWL API, and so Protégé, cannot read an annotation of a class after some of
its other clauses. So the writer starts the frame again:

```text
Class: ex:Teapot
    SubClassOf: ex:Pot

Class: ex:Teapot
    Annotations: rdfs:label "teapot"
```

It does so only in a class frame, for an annotation after `SubClassOf:`,
`EquivalentTo:`, `DisjointWith:` or `HasKey:`. What comes next stays in the new
frame. The declaration of `ex:Teapot` then comes twice when the text is read
back. Give the annotations of a class first to have one frame.

Brackets stand where the grammar needs them, and in three more places where the
OWL API, and so Protégé, refuses the text or reads something else without them:

```text
SubClassOf: not (ex:hasPart some ex:Lid)
SubClassOf: ex:hasPart some (not ex:Lid)
SubClassOf: ex:Teapot and (ex:weight some xsd:decimal)
SubClassOf: ex:code some ((xsd:string and ex:Short) or xsd:integer)
```

- Behind `not` and as a filler, everything has brackets but a name and `{...}`.
- Within `and` and `or`, a restriction has them if it ends in a data range. The
  last one could do without, but is written the same way.
- In a data range, `and` within `or` has them. The OWL API gives no error without
  them, but takes `or` first, and so reads another data range.

Each pair counts for `RenderLimits::depth` and for the `Limits::depth` of a
reader. So a chain such as `p some (p some (...))` counts twice for each step.

Each frame header maps to a declaration. A stream from `ManchesterReader`
declares every named frame, so it reads back to the same axioms, with one more
declaration for each frame that was started again.
When a frame that the stream did not declare is started, the reread document
gains that declaration. Typed errors report forms that Manchester syntax
cannot express: general class axioms, keys on class expressions,
characteristics, domains and ranges of inverse properties, facts with
inverse properties, annotated declarations, and an annotation assertion
about an IRI without an open frame for it. The first two and annotated
declarations have a form of [the OWL API](#writing-the-forms-of-the-owl-api) that
the writer can use. Manchester syntax also has no
base direction, so RDF 1.2 directional literals return
`RenderError::Unsupported`. A failed render writes nothing, and the writer
can continue. A failed sink write stops it. Prefixes, the ontology header,
imports and ontology annotations must appear in reader order, and `finish`
requires the `End` event.

Round-trip tests read the pinned W3C Primer and Manchester quick reference
examples, write them and read them back to the same axiom multiset. A
coverage document does the same for all 37 OWL 2 axiom kinds. See
[`tests/w3c/SOURCE.md`](tests/w3c/SOURCE.md).

## Writing the forms of the OWL API

The W3C grammar has no place for an axiom such as "everything with a lid is a
pot", nor for an annotation of a declaration. With `with_owl_api_forms` the
writer uses the form that the OWL API has for them:

```text
Class: ex:hasPart some ex:Lid
    SubClassOf: ex:Pot
    HasKey: ex:maker

Class: Annotations: rdfs:comment "new" ex:Pot
```

`with_commas_in_keys` is an option of its own: `HasKey: ex:maker, ex:number`. The
grammar has spaces there, but none of the three versions below reads a key with
more than one property then.

| Form | OWL API 4.5.29 | 5.1.20 | 5.5.1 |
| --- | --- | --- | --- |
| A class expression after `Class:` | opens | does not | opens |
| Annotations before a name | opens | does not | opens |
| `HasKey: p, q` | opens | opens | opens |
| `HasKey: p q` | does not | does not | does not |

Whether a program such as Protégé or ROBOT opens a file depends on the version of
the OWL API that it uses. There are two exceptions, which 4.5.29 and 5.5.1 do not
open either:

- `Class: Annotations: rdfs:label "Pot"@en ex:Pot`: a value with a language, or
  with a datatype behind quotes. `true` and `false` are written without quotes
  here, so they are no problem.
- `Class: ({ex:Lid} or ex:Pot) and ex:Red`: an expression that starts with `((`,
  `({` or `(inverse`. Another order of the operands can help.

They are written all the same. `opens_in_owl_api` tells for one axiom whether it
is such a case, so that a program can warn.
[`tests/owl_api/opens.txt`](tests/owl_api/opens.txt)
has 57 texts with the versions that open them.

An expression frame declares nothing, and the next axiom about the same expression
continues it. Everything that has a form in the grammar keeps that form. Axioms
about an inverse property stay an error. Read such a document with
`ManchesterReader::with_owl_api_forms`.

## Short numbers

The writer puts every number in quotes, with its datatype.
`ManchesterWriter::with_short_numbers` leaves them out where that is safe:

```text
Datatype: ex:Percentage
    EquivalentTo: xsd:integer[>= 0, <= 100]
Individual: ex:teapot
    Facts: ex:weight 1.5
    Facts: ex:code "007"^^xsd:integer
```

It is safe if the grammar of W3C, this crate and the OWL API all give the same
literal back, with the same datatype and the same text. The OWL API reads `007` as
`7`, so that number keeps its quotes. So does a float with an exponent, because it
gives `1.0E11` another text before Java 19. The documentation of the method has a
table of the numbers that are short.

The value of a facet is an exception. It is short only if its datatype is also the
one that is restricted. By the grammar, `xsd:decimal[>= 5]` has the value
`"5"^^xsd:integer`, but the OWL API reads `"5"^^xsd:decimal`.

`ManchesterWriter::with_short_numbers_in_facets` is an option of its own, for facets
alone. It writes that integer without quotes:

| The facet has | With this option | The OWL API reads that as | Without it | The OWL API reads that as |
| --- | --- | --- | --- | --- |
| `"5"^^xsd:integer` | `xsd:double[>= 5]` | `"5.0"^^xsd:double` | `xsd:double[>= "5"^^xsd:integer]` | `"5"^^xsd:integer` |
| `"5.0"^^xsd:decimal` | `xsd:double[>= 5.0]` | `"5.0"^^xsd:double` | `xsd:double[>= "5.0"^^xsd:decimal]` | `"5.0"^^xsd:decimal` |

No number is both an integer and an `xsd:double`, so for the OWL API the two forms
in a row mean different things. By the grammar they are the same. An integer is
short in `xsd:decimal`, `xsd:double`, `xsd:float`, `xsd:integer` and the datatypes
derived from it, and a decimal such as `5.0` in the first three.

The lengths of a text are such numbers too. The OWL API reads `xsd:string[length 5]`
as `"5"^^xsd:string`, and with quotes as `"5"^^xsd:integer`. So with this option the
integer after `length`, `minLength` and `maxLength` has no quotes.

Use it to write a Manchester document again that has `5` there. If the document has
`"5"^^xsd:integer`, the option changes what the OWL API reads.
`ManchesterReader::with_facet_numbers` reports for each such number whether it has
quotes, and where it is.
[`tests/owl_api/facets.txt`](tests/owl_api/facets.txt) has 218 restrictions with
the value that the OWL API reads.

A name that looks like a number is never written as one: `<http://example.org/2008>`
in the default namespace is `:2008`, with or without this option.

## Long clauses

The writer puts each axiom on one line. `ManchesterWriter::with_line_width` opens
a clause, a miscellaneous axiom, or an annotation of the ontology, that is longer
than so many characters. The rules are fixed, and made so that a small change in
an axiom changes few lines:

1. What fits on one line stays on one line. The limit counts characters, not
   bytes, and the indentation too. A comment beside the axiom does not count.
2. Otherwise the keyword ends the line, and each part has a line of its own,
   indented by four spaces: annotations, the operands of `and` and `or`, the
   members of a list or chain, facets. `and`, `or` and `o` start a line, a comma
   ends one.
3. The same goes for what is in brackets in each part. What comes before the
   bracket stays with it, and the closing bracket has a line of its own. An `and`
   within an `or` has no brackets. If it does not fit, it is indented more.
4. Whether a part fits depends only on its own text and its indentation, not on
   its neighbours.
5. Some things stay together, even on a line that is too long: a name, a literal,
   an inverse property, a facet and its value; the property and value of an
   annotation or fact; everything up to the bracket. So a clause with nothing to
   divide stays on the line of its keyword.
6. A text is never changed. If it has a line break, what it stands in does not
   fit.

A nested expression with a limit of 120 characters. Another operand adds one
line, wherever it goes:

```text
Class: ex:Teapot
    SubClassOf:
        ex:Pot
        and ex:hasPart some (
            ex:Spout
            and ex:madeOf some ex:Clay
            and ex:connectedTo some ex:TeapotBody
            and ex:hasShape some (ex:Straight or ex:Curved)
        )
        and ex:hasPart exactly 1 ex:Lid
    SubClassOf: ex:hasPart some ex:Handle
```

Annotations come on lines of their own, here with a limit of 100:

```text
Class: ex:Teapot
    SubClassOf:
        Annotations:
            skos:note "Agreed with the shop on 3 March.",
            Annotations: dcterms:creator ex:Shop dcterms:source <https://example.com/shop/rules>
        ex:Pot
        and ex:hasPart some ex:Lid
```

A long text is not divided, so opening the first of these would not help:

```text
Class: ex:Teapot
    Annotations: skos:definition "A pot with a spout, a lid and a handle, in which tea is brewed and from which it is poured into cups."@en
    Annotations:
        Annotations: dcterms:source <https://example.com/shop/glossary>
        skos:definition "A pot with a spout, a lid and a handle, in which tea is brewed and from which it is poured into cups."@en
```

An opened axiom reads back as the same axiom, and writing that again gives the
same text. The added line breaks and spaces count for
`RenderLimits::output_bytes`.

## Benchmarks

`cargo bench --bench comparison` compares the reader and writer with the
Rust crates that read Manchester syntax: the nom reader and writer of
[horned-owl](https://crates.io/crates/horned-owl) 7.1, the pest reader of
[horned-pest](https://crates.io/crates/horned-pest) 0.2 and the syntax-tree
reader of [tree-sitter-owl-ms](https://crates.io/crates/tree-sitter-owl-ms)
1.5, the grammar of the owl-ms language server. They are dev-dependencies
only. Before measuring, the benchmark asserts that every reader sees the same
axioms (frames, for the syntax-tree reader) and that every writer's output
reads back to them. The C heap of tree-sitter is routed through the tracking
allocator. The benchmark generates a 5.7 MB ontology with 20,000
classes and individuals and 220,097 axioms: labels, named and restriction
superclasses, unions, disjointness, types and facts. Set `BENCH_CLASSES` to
change its size. Times are the best of five runs. Peak heap is the largest
heap growth during one run, counted by a tracking allocator. The input
model of each writer is built before the measurement.

Results on an Apple M3 Max with Rust nightly 1.102:

| Operation | Time | Throughput | Peak heap |
| --- | ---: | ---: | ---: |
| read, owl-manchester-codec, streamed | 155 ms | 35.3 MiB/s | < 0.1 MiB |
| read, owl-manchester-codec, events collected | 164 ms | 33.4 MiB/s | 187.0 MiB |
| read, horned-owl 7.1 | 462 ms | 11.8 MiB/s | 58.8 MiB |
| read, horned-pest 0.2 | 1,802 ms | 3.0 MiB/s | 382.3 MiB |
| read, tree-sitter-owl-ms 1.5, syntax tree only | 533 ms | 10.3 MiB/s | 230.0 MiB |
| write, owl-manchester-codec | 46 ms | 118.4 MiB/s | 23.5 MiB |
| write, horned-owl 7.1 | 103 ms | 52.9 MiB/s | 50.0 MiB |

The streamed reader keeps its memory bounded. When every event is
collected, each axiom owns its IRI strings, so the collection takes more
memory than horned-owl, which interns IRIs.

`BENCH_RESULTS=<path>` writes the measurements as a TSV table. The weekly
`Competitor watch` workflow updates the competitors to their latest
compatible releases, runs the benchmark three times and opens an issue when a
competitor is both faster and smaller by more than 10 %
(`scripts/competitor_watch.py`). Dependabot keeps the competitor
dev-dependencies current.

## Standards and conformance targets

Support [OWL 2 Manchester Syntax, Second Edition](https://www.w3.org/TR/owl2-manchester-syntax/) with separate APIs for class expressions and complete ontology documents.

The shared RDF stack targets full [RDF 1.1](https://www.w3.org/TR/rdf11-concepts/) and
[RDF 1.2](https://www.w3.org/TR/rdf12-concepts/) support. Each RDF codec will
track applicable syntax, processing and round-trip evidence separately by
revision. Use pinned specification snapshots and official test suites, and
record draft revisions and unsupported cases explicitly. OWL codecs and
validators follow their OWL 2 specifications. The mapper owns conversion
between OWL structural values and RDF graphs.

These are implementation targets. Conformance will be reported with test evidence.

## Related projects

- [rdf-line-codec](https://github.com/legra-ai/rdf-line-codec)
- [rdf-turtle-codec](https://github.com/legra-ai/rdf-turtle-codec)
- [rdf-xml-codec](https://github.com/legra-ai/rdf-xml-codec)
- [rdf-jsonld-codec](https://github.com/legra-ai/rdf-jsonld-codec)
- [rdf-rdfa-codec](https://github.com/legra-ai/rdf-rdfa-codec)
- [owl-functional-codec](https://github.com/legra-ai/owl-functional-codec)
- [owl-xml-codec](https://github.com/legra-ai/owl-xml-codec)
- [owl-rdf-mapping](https://github.com/legra-ai/owl-rdf-mapping)
- [owl-profile-validator](https://github.com/legra-ai/owl-profile-validator)

See the [OWL ecosystem map](https://github.com/legra-ai/owl-structural-model/blob/main/ECOSYSTEM.md).
