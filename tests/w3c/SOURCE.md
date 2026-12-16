# W3C Manchester Syntax fixtures

Retrieved 2026-12-16.

## OWL 2 Primer

This software includes material copied from or derived from the [OWL 2 Web
Ontology Language Primer (Second Edition), 11 December 2012, section 13](https://www.w3.org/TR/2012/REC-owl2-primer-20121211/#Appendix:_The_Complete_Sample_Ontology).
Copyright © 2012 W3C® (MIT, ERCIM, Keio), All Rights Reserved.
W3C Recommendation. [W3C document license](https://www.w3.org/copyright/document-license-2023/).

`primer-section-13.omn` contains the HTML-decoded Manchester Syntax example,
with markup removed, NBSP replaced by ASCII space, trailing whitespace
removed, and one final newline. The SHA-256 digest of the decoded sample
before this normalization is
`bd7778e2dc786753bf8c27b35e6bb25b66cadd1cd7f502c37fde430312c9661b`.
The fixture digest is
`10ad9e70a7613af4bc6f9c09dfa433fb6d285cb80207073431894df5e14a1ed7`.

The reader accepts the fixture unchanged. The test supplies the data
properties `hasAge`, `hasSSN` and `otherOnt:age` to the property resolver and
compares the 131-event stream with a writer round trip.

## OWL 2 Manchester Syntax

This software includes material copied from or derived from [OWL 2 Web
Ontology Language Manchester Syntax (Second Edition), 11 December 2012,
section 3](https://www.w3.org/TR/2012/NOTE-owl2-manchester-syntax-20121211/#Quick_Reference).
Copyright © 2012 W3C® (MIT, ERCIM, Keio), All Rights Reserved.
W3C Working Group Note. [W3C document license](https://www.w3.org/copyright/document-license-2023/).

`manchester-section-3.omn` contains the quick reference example, normalized
in the same way. The SHA-256 digest of the decoded sample before
normalization is
`d290599cf92022908c9829cf87dd768deafb742394adcbe3de757f4711a2a763`.
The fixture digest is
`edf42e9ced31db44955fe18bc637d99dbddc1cb0fb1b0cd43588775ea728ef50`.

The example abbreviates repeated list items and annotations with `...`. The
test removes exactly these elisions in memory, in this order:
seven `    Annotations: ...` lines, ten `Annotations: ... ` prefixes,
eighteen ` ,...`, one `,...`, one `, ...` and one ` o...`. It names the
example's data properties for the resolver and compares the 69-event stream
with a writer round trip. The annotation property frame writes
`Range: integer`, which the reader expands to `xsd:integer`.
