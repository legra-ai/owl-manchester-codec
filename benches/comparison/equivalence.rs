use crate::{
    corpus::Corpus,
    subjects::{Codec, Horned},
    tree_sitter::TreeSitter,
};

/// Proof that every subject reads or writes the same ontology, so their
/// times and heap use compare like for like.
pub struct Equivalence;

impl Equivalence {
    /// horned-owl counts the ontology ID as a component; the codec emits it
    /// as a header event, not an axiom.
    const HORNED_EXTRA_COMPONENTS: usize = 1;

    /// Panic unless every reader sees the same axioms and every writer's
    /// output reads back to them. Returns the codec's axiom count.
    pub fn assert(corpus: &Corpus) -> usize {
        let codec = Codec::new();
        let axioms = codec.count(corpus);
        let components = axioms + Self::HORNED_EXTRA_COMPONENTS;
        assert_eq!(Horned::read(corpus).i().into_iter().count(), components);
        assert_eq!(
            Horned::read_pest(corpus).i().into_iter().count(),
            components
        );
        assert_eq!(TreeSitter::frames(corpus.text()), corpus.frames());

        let written = codec.render(&codec.events(corpus));
        let written = Corpus::from_written(corpus.classes(), written);
        assert_eq!(codec.count(&written), axioms, "codec output reads back");
        let written = Corpus::from_written(corpus.classes(), Horned::render(&Horned::read(corpus)));
        assert_eq!(
            Horned::read(&written).i().into_iter().count(),
            components,
            "horned-owl output reads back"
        );
        axioms
    }
}
