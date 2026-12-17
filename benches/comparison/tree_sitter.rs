use tree_sitter::{Node, Parser};

/// The tree-sitter grammar of the owl-ms language server, a concrete syntax
/// tree reader without an OWL model.
pub struct TreeSitter;

impl TreeSitter {
    const FRAME_KINDS: [&str; 6] = [
        "annotation_property_frame",
        "class_frame",
        "data_property_frame",
        "datatype_frame",
        "individual_frame",
        "object_property_frame",
    ];

    /// Parse `text` and return the number of frames in its syntax tree.
    pub fn frames(text: &str) -> usize {
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_owl_ms::LANGUAGE.into())
            .expect("owl-ms grammar loads");
        let tree = parser.parse(text, None).expect("tree-sitter parses");
        let root = tree.root_node();
        assert!(!root.has_error(), "tree-sitter-owl-ms reads the corpus");
        Self::count(root)
    }

    fn count(node: Node<'_>) -> usize {
        let mut cursor = node.walk();
        node.named_children(&mut cursor)
            .map(|child| {
                if Self::FRAME_KINDS.contains(&child.kind()) {
                    1
                } else {
                    Self::count(child)
                }
            })
            .sum()
    }
}
