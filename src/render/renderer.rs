use iri_rfc3987::Iri;
use owl_structural_model::{
    FacetRestriction, Individual, ObjectPropertyExpression, OwlDatatype, OwlLiteral,
};
use rdf_structural_model::{LiteralFacets, RDF_PLAIN_LITERAL};

use super::{Group, Layout, RenderError, RenderLimits};
use crate::{
    Limits,
    prefixes::LOCAL_GRAMMAR,
    short_number::ShortNumber,
    writer::{BuiltInName, WriterPrefixes},
};

/// The place of an expression, from the one that takes everything to the one
/// that takes the least without brackets.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Context {
    Description,
    /// An operand of `or`.
    Conjunction,
    /// An operand of `and`.
    Primary,
    /// Behind `not`, and the filler of a class restriction.
    Alone,
}

pub(crate) struct Renderer<'a> {
    pub(super) output: String,
    pub(super) limits: RenderLimits,
    pub(super) blank_scope: Option<&'a Iri<String>>,
    prefixes: Option<&'a mut WriterPrefixes>,
    /// How deep the annotations on annotations may go.
    annotation_depth: usize,
    /// Opens clauses that are too long, if asked for.
    layout: Option<&'a mut Layout>,
    /// Whether numbers go without quotes where that is safe.
    short_numbers: bool,
    facet_numbers: bool,
    /// Whether `true` and `false` go without quotes.
    bare_booleans: bool,
}

impl<'a> Renderer<'a> {
    pub(crate) fn new(
        limits: RenderLimits,
        blank_scope: Option<&'a Iri<String>>,
    ) -> Result<Self, RenderError> {
        if limits.depth > Limits::MAX_DEPTH {
            return Err(RenderError::InvalidDepth);
        }
        Ok(Self {
            output: String::new(),
            limits,
            blank_scope,
            prefixes: None,
            annotation_depth: Limits::ANNOTATION_DEPTH,
            layout: None,
            short_numbers: false,
            facet_numbers: false,
            bare_booleans: false,
        })
    }

    /// Write IRIs as prefixed names where these declarations allow it.
    #[must_use]
    pub(crate) fn with_prefixes(mut self, prefixes: &'a mut WriterPrefixes) -> Self {
        self.prefixes = Some(prefixes);
        self
    }

    /// Set the nesting limit of annotations.
    #[must_use]
    pub(crate) const fn with_annotation_depth(mut self, depth: usize) -> Self {
        self.annotation_depth = depth;
        self
    }

    /// Open what is too long for a line.
    #[must_use]
    pub(crate) fn with_layout(mut self, layout: Option<&'a mut Layout>) -> Self {
        self.layout = layout;
        if let Some(layout) = &mut self.layout {
            layout.clear();
        }
        self
    }

    /// Write numbers without quotes if they read back as the same literal.
    #[must_use]
    pub(crate) const fn with_short_numbers(mut self, short: bool) -> Self {
        self.short_numbers = short;
        self
    }

    /// Write numbers in facets without quotes if the OWL API reads the number.
    #[must_use]
    pub(crate) const fn with_facet_numbers(mut self, short: bool) -> Self {
        self.facet_numbers = short;
        self
    }

    pub(crate) const fn annotation_depth(&self) -> usize {
        self.annotation_depth
    }

    pub(crate) fn into_output(self) -> Result<String, RenderError> {
        match self.layout {
            Some(layout) => layout.apply(self.output, self.limits.output_bytes.get()),
            None => Ok(self.output),
        }
    }

    /// Take the text so far, with its lines laid out. What follows starts anew.
    pub(crate) fn take(&mut self) -> Result<String, RenderError> {
        let text = std::mem::take(&mut self.output);
        let Some(layout) = &mut self.layout else {
            return Ok(text);
        };
        let text = layout.apply(text, self.limits.output_bytes.get())?;
        layout.clear();
        Ok(text)
    }

    /// Write what `write` writes, with `true` and `false` without quotes.
    pub(crate) fn with_bare_booleans(
        &mut self,
        write: impl FnOnce(&mut Self) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        self.bare_booleans = true;
        let result = write(self);
        self.bare_booleans = false;
        result
    }

    /// Parts follow that get lines of their own if they do not fit on one.
    pub(crate) fn start(&mut self, group: Group) {
        if let Some(layout) = &mut self.layout {
            layout.start(self.output.len(), group);
        }
    }

    /// The next part of the group starts here.
    pub(crate) fn part(&mut self) {
        if let Some(layout) = &mut self.layout {
            layout.part(self.output.len());
        }
    }

    /// The group ends here.
    pub(crate) fn end(&mut self) {
        if let Some(layout) = &mut self.layout {
            layout.end(self.output.len());
        }
    }

    pub(crate) fn literal(&mut self, value: &OwlLiteral) -> Result<(), RenderError> {
        if self.bare_booleans && is_bare_boolean(value) {
            self.check_iri(value.metadata().datatype())?;
            return self.push(value.lexical());
        }
        if self.short_numbers
            && let Some(number) = ShortNumber::of(value)
        {
            return self.number(number, value);
        }
        self.quoted_literal(value)
    }

    /// `value` as `number`, without quotes.
    fn number(&mut self, number: ShortNumber<'_>, value: &OwlLiteral) -> Result<(), RenderError> {
        self.check_iri(value.metadata().datatype())?;
        number
            .parts()
            .into_iter()
            .try_for_each(|part| self.push(part))
    }

    /// The value of a facet of `datatype`. The OWL API gives a number without
    /// quotes this datatype, whatever its form.
    pub(super) fn facet_value(
        &mut self,
        restriction: &FacetRestriction,
        datatype: &Iri<String>,
    ) -> Result<(), RenderError> {
        let value = restriction.value();
        let own = value.metadata().datatype();
        if self.facet_numbers
            && matches!(value.metadata().facets(), LiteralFacets::None)
            && let Some(number) = ShortNumber::in_facet(
                value.lexical(),
                own.as_str(),
                restriction.facet().as_str(),
                datatype.as_str(),
            )
        {
            return self.number(number, value);
        }
        if own == datatype {
            self.literal(value)
        } else {
            self.quoted_literal(value)
        }
    }

    fn quoted_literal(&mut self, value: &OwlLiteral) -> Result<(), RenderError> {
        // The short form says the same: `"tea"@en`.
        let plain;
        let value = if value.metadata().datatype().as_str() == RDF_PLAIN_LITERAL {
            plain = OwlLiteral::from_plain_literal(value.lexical());
            &plain
        } else {
            value
        };
        let metadata = value.metadata();
        self.check_iri(metadata.datatype())?;
        self.push("\"")?;
        self.check_output(value.lexical().len())?;
        let mut start = 0;
        for (index, ch) in value.lexical().char_indices() {
            if matches!(ch, '\\' | '"') {
                self.push(&value.lexical()[start..index])?;
                self.push("\\")?;
                start = index;
            }
        }
        self.push(&value.lexical()[start..])?;
        self.push("\"")?;
        match metadata.facets() {
            LiteralFacets::None if metadata.datatype().as_str() == OwlDatatype::String.as_str() => {
                Ok(())
            }
            LiteralFacets::None => {
                self.push("^^")?;
                self.iri(metadata.datatype())
            }
            LiteralFacets::Language(tag) => {
                self.push("@")?;
                self.push(tag.as_str())
            }
            LiteralFacets::Directional { .. } => Err(RenderError::Unsupported),
        }
    }

    pub(crate) fn individual(&mut self, individual: &Individual) -> Result<(), RenderError> {
        match individual {
            Individual::Named(iri) => self.iri(iri),
            Individual::Anonymous(blank) => {
                if self.blank_scope != Some(blank.scope()) {
                    return Err(RenderError::BlankNodeScope);
                }
                self.check_iri(blank.scope())?;
                if LOCAL_GRAMMAR.validate(blank.label()).is_err() {
                    return Err(RenderError::BlankNodeLabel);
                }
                self.push("_:")?;
                self.push(blank.label())
            }
        }
    }

    pub(crate) fn property(
        &mut self,
        property: &ObjectPropertyExpression,
    ) -> Result<(), RenderError> {
        match property {
            ObjectPropertyExpression::Named(iri) => self.iri(iri),
            ObjectPropertyExpression::InverseOf(iri) => {
                self.push("inverse ")?;
                self.iri(iri)
            }
        }
    }

    pub(crate) fn iri(&mut self, iri: &Iri<String>) -> Result<(), RenderError> {
        self.check_iri(iri)?;
        if self.prefixes.is_some()
            && let Some(name) = BuiltInName::of(iri)
        {
            return name
                .parts()
                .into_iter()
                .try_for_each(|part| self.push(part));
        }
        let name = self
            .prefixes
            .as_mut()
            .and_then(|prefixes| prefixes.name(iri));
        if let Some(name) = name {
            let limit = self.limits.output_bytes.get();
            if name.len() > limit - self.output.len() {
                return Err(RenderError::OutputLimit { limit });
            }
            self.output.push_str(name.head());
            self.output.push_str(name.local().as_str());
            return Ok(());
        }
        self.full_iri(iri)
    }

    /// Write `iri` in full, also if a prefix could shorten it.
    pub(crate) fn full_iri(&mut self, iri: &Iri<String>) -> Result<(), RenderError> {
        self.check_iri(iri)?;
        self.push("<")?;
        self.push(iri.as_str())?;
        self.push(">")
    }

    pub(super) fn check_iri(&self, iri: &Iri<String>) -> Result<(), RenderError> {
        let limit = self.limits.iri_bytes.get();
        if iri.as_str().len() > limit {
            return Err(RenderError::IriLimit { limit });
        }
        Ok(())
    }

    pub(super) fn descend(&self, depth: usize) -> Result<usize, RenderError> {
        let limit = self.limits.depth;
        if depth >= limit {
            return Err(RenderError::DepthLimit { limit });
        }
        Ok(depth + 1)
    }

    pub(crate) fn push(&mut self, value: &str) -> Result<(), RenderError> {
        self.check_output(value.len())?;
        self.output.push_str(value);
        Ok(())
    }

    pub(super) fn check_output(&self, bytes: usize) -> Result<(), RenderError> {
        let limit = self.limits.output_bytes.get();
        if bytes > limit - self.output.len() {
            return Err(RenderError::OutputLimit { limit });
        }
        Ok(())
    }
}

/// Whether `value` can be the word `true` or `false`, which the OWL API and the
/// reader of this crate take for a boolean.
pub(crate) fn is_bare_boolean(value: &OwlLiteral) -> bool {
    let metadata = value.metadata();
    metadata.datatype().as_str() == OwlDatatype::Boolean.as_str()
        && matches!(metadata.facets(), LiteralFacets::None)
        && matches!(value.lexical(), "true" | "false")
}
