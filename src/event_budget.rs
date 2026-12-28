//! [`EventBudget`]: how much one event or editor expression may hold.

/// The size of what is being read, checked before it grows.
///
/// The operand and depth limits count names, not bytes, and a short prefixed
/// name can stand for a long namespace. This bounds the bytes whatever the
/// shape.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EventBudget {
    limit: usize,
    used: usize,
}

/// More than the budget would be held.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Exceeded {
    pub(crate) limit: usize,
}

impl EventBudget {
    /// The least default limit, and the one for editor expressions.
    const DEFAULT: usize = 64 << 20;

    /// Bytes charged for the structure around a name, literal or nested
    /// expression.
    const STRUCTURE: usize = 256;

    pub(crate) const fn new(limit: usize) -> Self {
        Self { limit, used: 0 }
    }

    /// A budget of which `used` bytes were counted before.
    pub(crate) const fn resumed(limit: usize, used: usize) -> Self {
        Self { limit, used }
    }

    pub(crate) const fn limit(&self) -> usize {
        self.limit
    }

    /// The default for names of at most `name_bytes`: a few of the longest
    /// names always fit.
    pub(crate) fn for_names(name_bytes: usize) -> Self {
        Self::new(Self::DEFAULT.max(name_bytes.saturating_mul(4)))
    }

    /// Forget the previous event.
    pub(crate) const fn start_event(&mut self) {
        self.used = 0;
    }

    /// What was counted since the event started.
    pub(crate) const fn used(&self) -> usize {
        self.used
    }

    /// Count a part with `text` bytes of its own.
    #[inline]
    pub(crate) const fn charge(&mut self, text: usize) -> Result<(), Exceeded> {
        let used = self
            .used
            .saturating_add(text)
            .saturating_add(Self::STRUCTURE);
        if used > self.limit {
            return Err(Exceeded { limit: self.limit });
        }
        self.used = used;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use owl_structural_model::{ClassExpression, DataRange, FacetRestriction, OwlLiteral};

    use super::EventBudget;

    #[test]
    fn the_charge_covers_the_structure() {
        for size in [
            size_of::<ClassExpression>(),
            size_of::<DataRange>(),
            // A facet and its literal are charged separately.
            size_of::<FacetRestriction>() / 2,
            size_of::<OwlLiteral>(),
        ] {
            assert!(size <= EventBudget::STRUCTURE, "{size}");
        }
    }

    #[test]
    fn a_new_event_has_the_whole_budget() {
        let mut budget = EventBudget::new(500);
        assert!(budget.charge(100).is_ok());
        assert!(budget.charge(0).is_err());
        assert!(budget.charge(usize::MAX).is_err());
        budget.start_event();
        assert!(budget.charge(244).is_ok());
    }
}
