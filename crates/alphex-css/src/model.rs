//! Core data model: stylesheets, rules, declarations, and the element tree.

use crate::selector::Selector;

/// A parsed stylesheet: a flat list of style rules.
///
/// At-rules are skipped during parsing and never appear here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stylesheet {
    /// Style rules in source order.
    pub rules: Vec<StyleRule>,
}

/// A single CSS style rule: a selector list plus a declaration block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleRule {
    /// Selectors; the rule applies when ANY of them matches.
    pub selectors: Vec<Selector>,
    /// Declarations in source order.
    pub declarations: Vec<Declaration>,
}

/// A single `property: value` declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    /// Property name, lowercased during parsing (e.g. `"color"`).
    pub property: String,
    /// Raw value text, trimmed (case preserved, quotes kept).
    pub value: String,
    /// Whether the declaration carried `!important`.
    pub important: bool,
}

/// A node of the element tree used for selector matching.
///
/// The tree is a flat slice; `parent` indexes into the same slice
/// (`None` for a root). Matching only walks ancestors, so no child lists
/// are needed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElementNode {
    /// Element tag name. Matched case-insensitively against `Tag` selectors
    /// (HTML tag matching is ASCII case-insensitive).
    pub tag: String,
    /// Value of the element's `id` attribute, if any. Matched case-sensitively.
    pub id: Option<String>,
    /// Class names from the element's `class` attribute. Matched
    /// case-sensitively.
    pub classes: Vec<String>,
    /// Index of the parent element in the same slice, or `None` at a root.
    pub parent: Option<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_types_are_constructible() {
        let sheet = Stylesheet {
            rules: vec![StyleRule {
                selectors: vec![],
                declarations: vec![Declaration {
                    property: "color".into(),
                    value: "red".into(),
                    important: false,
                }],
            }],
        };
        assert_eq!(sheet.rules.len(), 1);
        assert_eq!(sheet.rules[0].declarations[0].property, "color");

        let node = ElementNode {
            tag: "p".into(),
            id: Some("top".into()),
            classes: vec!["note".into()],
            parent: None,
        };
        assert_eq!(node.tag, "p");
        assert_eq!(node.id.as_deref(), Some("top"));
        assert_eq!(node.classes, vec!["note".to_string()]);
    }
}
