//! Cascade: collecting matching declarations and resolving them by
//! importance, specificity, and source order.

use std::collections::HashMap;

use crate::model::{ElementNode, Stylesheet};
use crate::selector::Specificity;

/// Compute the cascaded style for the element at `index`.
///
/// A rule participates when ANY of its selectors matches, using the highest
/// specificity among its matching selectors. Matching declarations are
/// sorted ascending by `(important, specificity, source order)` and applied
/// in that order, so later entries win per property:
///
/// - `!important` beats any normal declaration,
/// - higher specificity wins among declarations of equal importance,
/// - source order breaks remaining ties (later wins).
///
/// The output contains one entry per property, ordered by the source order
/// of the winning declaration. An element matched by nothing yields an
/// empty vector, as does an out-of-range index.
///
/// Limitations (documented): there is no user-agent stylesheet, no
/// user-origin styles, no cascade layers, no inheritance, and no shorthand
/// property expansion — only author rules from the parsed stylesheet.
pub fn computed_style(
    sheet: &Stylesheet,
    nodes: &[ElementNode],
    index: usize,
) -> Vec<(String, String)> {
    // (source order, important, specificity, property, value)
    let mut entries: Vec<(usize, bool, Specificity, String, String)> = Vec::new();
    let mut order: usize = 0;
    for rule in &sheet.rules {
        let mut best: Option<Specificity> = None;
        for sel in &rule.selectors {
            if sel.matches(nodes, index) {
                let spec = sel.specificity();
                if best.is_none_or(|b| spec > b) {
                    best = Some(spec);
                }
            }
        }
        let Some(spec) = best else {
            continue;
        };
        for decl in &rule.declarations {
            entries.push((
                order,
                decl.important,
                spec,
                decl.property.clone(),
                decl.value.clone(),
            ));
            order += 1;
        }
    }

    // Ascending sort; applying in order means the last write per property
    // wins, i.e. the highest-priority declaration.
    entries.sort_by(|a, b| (a.1, &a.2, a.0).cmp(&(b.1, &b.2, b.0)));

    let mut winners: HashMap<String, (usize, String)> = HashMap::new();
    for (ord, _important, _spec, property, value) in entries {
        winners.insert(property, (ord, value));
    }

    let mut out: Vec<(usize, String, String)> = winners
        .into_iter()
        .map(|(property, (ord, value))| (ord, property, value))
        .collect();
    out.sort_by_key(|(ord, _, _)| *ord);
    out.into_iter()
        .map(|(_, property, value)| (property, value))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::CssLimits;
    use crate::parser::parse_stylesheet;

    fn nodes() -> Vec<ElementNode> {
        vec![
            ElementNode {
                tag: "html".into(),
                id: None,
                classes: vec![],
                parent: None,
            }, // 0
            ElementNode {
                tag: "body".into(),
                id: Some("top".into()),
                classes: vec![],
                parent: Some(0),
            }, // 1
            ElementNode {
                tag: "p".into(),
                id: None,
                classes: vec!["note".into()],
                parent: Some(1),
            }, // 2
        ]
    }

    fn style_for(css: &str, t: &[ElementNode], index: usize) -> Vec<(String, String)> {
        let sheet = parse_stylesheet(css, &CssLimits::default()).unwrap();
        computed_style(&sheet, t, index)
    }

    fn get<'a>(style: &'a [(String, String)], prop: &str) -> Option<&'a str> {
        style
            .iter()
            .find(|(p, _)| p == prop)
            .map(|(_, v)| v.as_str())
    }

    #[test]
    fn collects_matching_declarations() {
        let t = nodes();
        let style = style_for("p { color: red; margin: 0 }", &t, 2);
        assert_eq!(style.len(), 2);
        assert_eq!(get(&style, "color"), Some("red"));
        assert_eq!(get(&style, "margin"), Some("0"));
    }

    #[test]
    fn non_matching_rules_yield_empty_style() {
        let t = nodes();
        assert!(style_for("div { color: red }", &t, 2).is_empty());
        assert!(style_for("p { color: red }", &t, 0).is_empty());
        assert!(style_for("body > html { color: red }", &t, 0).is_empty());
    }

    #[test]
    fn any_selector_in_a_list_can_match() {
        let t = nodes();
        let style = style_for("div, .note { color: red }", &t, 2);
        assert_eq!(get(&style, "color"), Some("red"));
        // The non-matching selector must not drag specificity down or up:
        // `div` (0,0,1) vs `.note` (0,1,0) — the matching one wins the rule.
        let style = style_for("p { color: a } div, .note { color: b }", &t, 2);
        assert_eq!(get(&style, "color"), Some("b"));
    }

    #[test]
    fn specificity_beats_later_source_order() {
        let t = nodes();
        let style = style_for("p { color: a } .note { color: b }", &t, 2);
        assert_eq!(get(&style, "color"), Some("b"));
        // Same result when the more specific rule comes first.
        let style = style_for(".note { color: b } p { color: a }", &t, 2);
        assert_eq!(get(&style, "color"), Some("b"));
        // An ID beats a class regardless of order.
        let style = style_for("#top { color: a } .note { color: b }", &t, 1);
        assert_eq!(get(&style, "color"), Some("a"));
    }

    #[test]
    fn source_order_breaks_specificity_ties() {
        let t = nodes();
        let style = style_for("p { color: a } p { color: b }", &t, 2);
        assert_eq!(get(&style, "color"), Some("b"));
        // Also within one rule.
        let style = style_for("p { color: a; color: b }", &t, 2);
        assert_eq!(get(&style, "color"), Some("b"));
    }

    #[test]
    fn specificity_of_the_matching_selector_is_used() {
        let t = nodes();
        // `body p` is (0,0,2) and beats `p` (0,0,1) in both orders.
        let style = style_for("p { color: a } body p { color: b }", &t, 2);
        assert_eq!(get(&style, "color"), Some("b"));
        let style = style_for("body p { color: b } p { color: a }", &t, 2);
        assert_eq!(get(&style, "color"), Some("b"));
        // A rule whose high-specificity selector does NOT match is skipped
        // entirely; the rule only participates through matching selectors.
        let style = style_for("#top { color: a } .note { color: b }", &t, 2);
        assert_eq!(get(&style, "color"), Some("b"));
    }

    #[test]
    fn important_beats_later_normal() {
        let t = nodes();
        let style = style_for("p { color: a !important } .note { color: b }", &t, 2);
        assert_eq!(get(&style, "color"), Some("a"));
        // Even against a more specific normal declaration.
        let style = style_for("p { color: a !important } body p { color: b }", &t, 2);
        assert_eq!(get(&style, "color"), Some("a"));
        // A later normal declaration of another property still applies.
        let style = style_for("p { color: a !important } p { margin: 0 }", &t, 2);
        assert_eq!(get(&style, "color"), Some("a"));
        assert_eq!(get(&style, "margin"), Some("0"));
    }

    #[test]
    fn important_declarations_still_follow_specificity_and_order() {
        let t = nodes();
        let style = style_for("p { color: a !important } body p { color: b !important }", &t, 2);
        assert_eq!(get(&style, "color"), Some("b"));
        let style = style_for("p { color: a !important } p { color: b !important }", &t, 2);
        assert_eq!(get(&style, "color"), Some("b"));
    }

    #[test]
    fn normal_and_important_interleaved() {
        let t = nodes();
        let style = style_for(
            "p { a: 1; b: 1 } .note { a: 2 !important; b: 2 } body p { a: 3; b: 3 !important }",
            &t,
            2,
        );
        assert_eq!(get(&style, "a"), Some("2"));
        assert_eq!(get(&style, "b"), Some("3"));
    }

    #[test]
    fn output_is_ordered_by_winning_source_order() {
        let t = nodes();
        let style = style_for("p { color: red; margin: 0 } .note { color: blue }", &t, 2);
        assert_eq!(
            style,
            vec![
                ("margin".to_string(), "0".to_string()),
                ("color".to_string(), "blue".to_string()),
            ]
        );
    }

    #[test]
    fn descendant_and_child_matching_inside_the_cascade() {
        let t = nodes();
        let style = style_for("body > p { color: red }", &t, 2);
        assert_eq!(get(&style, "color"), Some("red"));
        let style = style_for("html > p { color: red }", &t, 2);
        assert!(style.is_empty());
        let style = style_for("html p { color: red }", &t, 2);
        assert_eq!(get(&style, "color"), Some("red"));
    }

    #[test]
    fn out_of_range_index_yields_empty_style() {
        let t = nodes();
        let sheet = parse_stylesheet("p { color: red }", &CssLimits::default()).unwrap();
        assert!(computed_style(&sheet, &t, 99).is_empty());
    }

    #[test]
    fn empty_stylesheet_yields_empty_style() {
        let t = nodes();
        assert!(style_for("", &t, 2).is_empty());
    }
}
