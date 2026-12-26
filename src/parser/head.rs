use owl_structural_model::{Cardinality, ClassExpression, ObjectPropertyExpression};

/// What was read without going a level deeper.
pub(super) enum Flat {
    Complete(ClassExpression),
    /// The class filler is next, at this depth.
    Open(Head, usize),
}

/// An object restriction whose filler was not read yet.
pub(super) enum Head {
    Some(ObjectPropertyExpression),
    Only(ObjectPropertyExpression),
    Min(Cardinality, ObjectPropertyExpression),
    Max(Cardinality, ObjectPropertyExpression),
    Exactly(Cardinality, ObjectPropertyExpression),
}

impl Head {
    /// The whole restriction.
    pub(super) fn with_filler(self, filler: ClassExpression) -> ClassExpression {
        use ClassExpression as Expr;
        match self {
            Self::Some(property) => Expr::object_some_values_from(property, filler),
            Self::Only(property) => Expr::object_all_values_from(property, filler),
            Self::Min(count, property) => {
                Expr::object_min_cardinality(count, property, Some(filler))
            }
            Self::Max(count, property) => {
                Expr::object_max_cardinality(count, property, Some(filler))
            }
            Self::Exactly(count, property) => {
                Expr::object_exact_cardinality(count, property, Some(filler))
            }
        }
    }
}
