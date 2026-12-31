use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use owl_structural_model::{Axiom, Comment, EventComments};
use tokio::io::{AsyncWrite, AsyncWriteExt};

use super::{WriteError, event::EventWriter};
use crate::{DocumentEvent, Limits, RenderLimits};

/// Streaming writer for [`DocumentEvent`]s into a Tokio sink.
///
/// It consumes the reader's event stream in order and keeps only the open
/// frame subject, so memory does not grow with the ontology. Consecutive
/// axioms about the same frame subject share one frame; any other axiom
/// starts a new frame or, for the miscellaneous forms, closes the frame.
/// Two-operand equivalence, disjointness and individual relations become
/// clauses of the open frame when it is the frame of one operand and
/// miscellaneous axioms otherwise.
///
/// A frame header maps back to a declaration. A declaration event always
/// writes a new header, so a stream from [`crate::ManchesterReader`] reads
/// back to the same axiom multiset. When another axiom starts a frame that
/// the stream did not declare, the reread document gains that declaration.
///
/// In a class frame, an annotation that comes after a `SubClassOf:`,
/// `EquivalentTo:`, `DisjointWith:` or `HasKey:` clause starts the frame again,
/// because the OWL API cannot read it there. The reread document then has the
/// declaration of the class twice. A caller that gives the annotations first
/// gets one frame.
///
/// Prefix declarations keep their full namespace IRIs, and those of the
/// ontology, its version and its imports are also written in full, as the OWL
/// API does. Every other IRI is written as a prefixed name when a declared
/// namespace (the longest one) leaves a SPARQL 1.0 `PN_LOCAL` local part, and
/// as `<full IRI>` otherwise.
/// A redeclared prefix name is refused.
///
/// Three kinds of name do not follow this rule, because the OWL API, and so
/// Protégé, cannot open the file otherwise:
///
/// - An IRI as the value of an annotation is in full: `ex:n <http://example.org/abc>`.
///   The OWL API refuses `ex:n ex:abc` if the document has no frame for `ex:abc`.
/// - So is an IRI in `Domain:` and `Range:` of an annotation property.
/// - A name that OWL 2 itself defines, such as `owl:Thing`, `rdfs:label` and
///   `xsd:integer`, always has its standard prefix, declared or not. The grammar
///   pre-defines these prefixes, and the OWL API refuses `owl:Thing` and
///   `rdfs:label` in full or with another prefix.
///
/// In most other places the OWL API refuses each name that has no frame, however
/// it is written, and the writer adds none, because a frame declares the entity.
/// Declare the entity then, or use another syntax for the OWL API.
///
/// `limits.output_bytes` bounds the text of one event. A failed render
/// writes nothing and the writer may continue.
/// A failed sink write stops the writer.
///
/// Dropping an in-flight call can leave a partial event in the sink, so
/// later calls refuse to resume.
pub struct ManchesterWriter<W> {
    sink: W,
    events: EventWriter,
    stopped: bool,
}

impl<W: AsyncWrite + Unpin> ManchesterWriter<W> {
    pub fn new(sink: W, limits: RenderLimits) -> Result<Self, WriteError> {
        Ok(Self {
            sink,
            events: EventWriter::new(limits)?,
            stopped: false,
        })
    }

    /// Set the document scope of the anonymous individuals to be written.
    #[must_use]
    pub fn with_blank_scope(mut self, scope: Iri<String>) -> Self {
        self.events.set_blank_scope(scope);
        self
    }

    /// Set how deep annotations on annotations may nest (default: 64). A
    /// depth above [`Limits::MAX_DEPTH`] is lowered to it.
    #[must_use]
    pub const fn with_annotation_depth_limit(mut self, depth: NonZeroUsize) -> Self {
        self.events.set_annotation_depth(Limits::capped(depth));
        self
    }

    /// Open a clause, or another axiom or annotation, that is longer than
    /// `characters` over several lines, each step indented by four spaces.
    /// Without this, each is one line.
    ///
    /// The indentation counts, and a comment beside the axiom does not. Some
    /// things are never divided, such as a literal, so a line can still be
    /// longer. The README has the rules. The spaces count for
    /// [`RenderLimits::output_bytes`]. The text on one line, the opened one
    /// and the places of its operands are held together, so an event can take
    /// several times that limit.
    #[must_use]
    pub fn with_line_width(mut self, characters: NonZeroUsize) -> Self {
        self.events.set_line_width(characters.get());
        self
    }

    /// Write a number without quotes, as `5` for `"5"^^xsd:integer`, where that
    /// is safe. Without this, every number has quotes and its datatype.
    ///
    /// It is safe if the grammar of W3C, this crate and the OWL API all give the
    /// same literal back, with the same datatype and lexical form:
    ///
    /// | Datatype | Short | Keeps its quotes |
    /// | --- | --- | --- |
    /// | `xsd:integer` | `5`, `-5`, from -2147483648 to 2147483647 | `+5`, `05`, `-0`: the OWL API reads `5`, `5` and `0`. `3000000000`: it reads a decimal |
    /// | `xsd:decimal` | `1.5`, `+1.5`, `01.50`: digits on both sides of the point | `5`: an integer. `.5` and `5.`: not in the grammar |
    /// | `xsd:float` | `5.0f`, `0.001f`, `1234560.0f`: the text that Java gives the number, from 0.001 to 9999999, with at most six digits | `5`, `+5.0`, `.5`, `1.50`, `1e3`: the OWL API reads `5.0`, `5.0`, `0.5`, `1.5` and `1000.0`. `1.0E11`: before Java 19 it reads `9.9999998E10`. `INF`, `NaN`: not in the grammar |
    /// | Any other, such as `xsd:double` | | All: there is no short form |
    ///
    /// This was tried with the OWL API 4.5.29, 5.1.20 and 5.5.1 on Java 8 (not
    /// 5.5.1), 11, 17, 22 and 27. The text of every float that is short was also
    /// tried in Java itself, on these and on 21.
    ///
    /// The value of a facet is an exception. It is short only if its datatype is
    /// also the one that is restricted, as in `xsd:decimal[>= 1.5]`. By the
    /// grammar, `xsd:decimal[>= 5]` has the value `"5"^^xsd:integer`, but the OWL
    /// API gives it the datatype before the bracket and reads
    /// `"5"^^xsd:decimal`. So that integer keeps its quotes, unless
    /// [`Self::with_short_numbers_in_facets`] is on too.
    #[must_use]
    pub const fn with_short_numbers(mut self) -> Self {
        self.events.set_short_numbers();
        self
    }

    /// Write `xsd:double[>= 5]` for a facet with the value `"5"^^xsd:integer`.
    ///
    /// By the W3C grammar and for this crate that is the same literal. The OWL
    /// API takes a number without quotes in a facet for one of the restricted
    /// datatype, here `"5.0"^^xsd:double`. With quotes it reads an integer, which
    /// is not in the value space of `xsd:double`. So this option keeps what the
    /// OWL API reads from a document that has `5` there, and changes it for one
    /// that has `"5"^^xsd:integer`. The reader tells which of them a document
    /// has: [`with_facet_numbers`].
    ///
    /// These numbers in a facet have no quotes:
    ///
    /// | Datatype of the number | Restricted datatype |
    /// | --- | --- |
    /// | `xsd:integer`, such as `5`, `+5`, `05`, `3000000000` | `xsd:decimal`, `xsd:double`, `xsd:float`, `xsd:integer` and the datatypes derived from it, such as `xsd:long` |
    /// | `xsd:integer`, after `length`, `minLength` or `maxLength` | `xsd:string` and the datatypes derived from it, `rdf:PlainLiteral`, `xsd:anyURI`, `xsd:hexBinary`, `xsd:base64Binary` |
    /// | `xsd:decimal`, such as `5.0` | `xsd:decimal`, `xsd:double`, `xsd:float` |
    /// | `xsd:float`, such as `5.0f` | `xsd:float`, for the texts that [`Self::with_short_numbers`] has in its table |
    ///
    /// Every other value keeps its quotes, such as `5.0` in `xsd:integer`: the OWL
    /// API would read `"5.0"^^xsd:integer`, which is no integer.
    ///
    /// This option is for facets alone, and works with and without
    /// [`Self::with_short_numbers`], which is for all numbers and never changes
    /// what the OWL API reads. The OWL API 4.5.29, 5.1.20 and 5.5.1 read the same.
    /// `tests/owl_api/SOURCE.md` tells how this was tried.
    ///
    /// [`with_facet_numbers`]: crate::ManchesterReader::with_facet_numbers
    #[must_use]
    pub const fn with_short_numbers_in_facets(mut self) -> Self {
        self.events.set_facet_numbers();
        self
    }

    /// Write two forms that the OWL API has and the W3C grammar does not.
    /// Without this, each of these axioms is [`WriteError::Unsupported`].
    ///
    /// A `SubClassOf` or `HasKey` about a class expression gets a frame, which
    /// declares nothing:
    ///
    /// ```text
    /// Class: ex:hasPart some ex:Lid
    ///     SubClassOf: ex:Pot
    /// ```
    ///
    /// The annotations of a declaration stand before the name:
    ///
    /// ```text
    /// Class: Annotations: rdfs:comment "new" ex:Pot
    /// ```
    ///
    /// The boolean values `true` and `false` have no quotes there. What the
    /// grammar has a form for is written in that form, such as
    /// `EquivalentClasses:` with a class expression. Axioms about an inverse
    /// property stay an error.
    ///
    /// The reader needs [`with_owl_api_forms`] for such a document. The OWL API
    /// 4.5.29 and 5.5.1 open both forms, with two exceptions that
    /// [`Self::opens_in_owl_api`] finds. 5.1.20 opens neither. This was tried;
    /// `tests/owl_api/SOURCE.md` tells how.
    ///
    /// [`with_owl_api_forms`]: crate::ManchesterReader::with_owl_api_forms
    #[must_use]
    pub const fn with_owl_api_forms(mut self) -> Self {
        self.events.forms().owl_api = true;
        self
    }

    /// Write commas between the properties of a key: `HasKey: ex:p, ex:q`.
    /// Without this there are spaces, as in the W3C grammar.
    ///
    /// No version of the OWL API that was tried (4.5.29, 5.1.20 and 5.5.1) reads
    /// the W3C form of a key with more than one property. All three read commas.
    /// The reader needs [`with_owl_api_forms`] for them.
    ///
    /// [`with_owl_api_forms`]: crate::ManchesterReader::with_owl_api_forms
    #[must_use]
    pub const fn with_commas_in_keys(mut self) -> Self {
        self.events.forms().key_commas = true;
        self
    }

    /// Whether the OWL API 4.5.29 and 5.5.1 open the form in which this writer,
    /// with its options, writes `axiom`. They do not open:
    ///
    /// - an annotated declaration with a value that has a language, or a
    ///   datatype behind quotes: `Class: Annotations: rdfs:label "Pot"@en ex:Pot`.
    ///   They do open it if the document also has a frame for the same entity
    ///   without such annotations;
    /// - a frame about an expression that starts with `((`, `({` or `(inverse`,
    ///   such as `({ex:Lid} or ex:Pot) and ex:Red`. Another order of the operands
    ///   can help;
    /// - a key with more than one property, without [`Self::with_commas_in_keys`].
    ///
    /// This looks at the axiom alone. The OWL API can also refuse a document for
    /// another reason, such as a name without a frame. The answer says nothing
    /// about an axiom that this writer refuses.
    pub fn opens_in_owl_api(&self, axiom: &Axiom) -> bool {
        self.events.opens_in_owl_api(axiom)
    }

    /// Write one event.
    ///
    /// Dropping the future once it was polled and before it is ready stops
    /// the writer: every later call returns [`WriteError::Stopped`].
    pub async fn write_event(&mut self, event: &DocumentEvent) -> Result<(), WriteError> {
        self.write_commented(event, EventComments::default()).await
    }

    /// Write one event with the comments above and beside it. The output
    /// limit is for all of them together, and if the event is refused, no
    /// comment is written. A comment above an axiom that opens a frame is
    /// above the frame.
    ///
    /// A comment ends with its line in this syntax. So one of several lines
    /// becomes as many comments, and of those beside the event only the
    /// first stays there, if it is a single line. The others go above it. An
    /// empty line follows a comment that is
    /// [detached](Comment::is_detached).
    pub async fn write_commented(
        &mut self,
        event: &DocumentEvent,
        comments: EventComments<'_>,
    ) -> Result<(), WriteError> {
        if self.stopped {
            return Err(WriteError::Stopped);
        }
        let text = self.events.render(event, comments)?;
        self.deliver(&text).await
    }

    /// Write comments that belong to no event, each on lines of its own:
    /// those of the document before its first event or after
    /// [`DocumentEvent::End`]. An empty line follows one that is
    /// [detached](Comment::is_detached).
    ///
    /// Together they are limited as one event is. The syntax does not mark
    /// the end of an ontology, so a reader takes the comments after the last
    /// axiom as those above [`DocumentEvent::End`].
    pub async fn write_comments(&mut self, comments: &[Comment]) -> Result<(), WriteError> {
        if self.stopped {
            return Err(WriteError::Stopped);
        }
        let text = self.events.comments(comments)?;
        self.deliver(&text).await
    }

    /// Write an empty line, to set apart groups of axioms for example. Nothing
    /// is written if there is one already, or at the start of the document.
    ///
    /// A comment that comes last before it reads back as
    /// [detached](Comment::is_detached).
    pub async fn write_empty_line(&mut self) -> Result<(), WriteError> {
        if self.stopped {
            return Err(WriteError::Stopped);
        }
        if self.events.is_spaced() {
            return Ok(());
        }
        self.deliver("\n").await?;
        self.events.spaced();
        Ok(())
    }

    async fn deliver(&mut self, text: &str) -> Result<(), WriteError> {
        self.stopped = true;
        self.sink.write_all(text.as_bytes()).await?;
        if self.events.is_done() {
            self.sink.flush().await?;
        }
        self.stopped = false;
        Ok(())
    }

    /// Return the sink after the `End` event.
    pub fn finish(self) -> Result<W, WriteError> {
        self.check_finished()?;
        Ok(self.sink)
    }

    fn check_finished(&self) -> Result<(), WriteError> {
        if self.stopped {
            return Err(WriteError::Stopped);
        }
        if !self.events.is_done() {
            return Err(WriteError::Incomplete);
        }
        Ok(())
    }
}
