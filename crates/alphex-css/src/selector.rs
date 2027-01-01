//! Selector model: parsing, specificity, and matching against an element tree.
//!
//! Supported syntax:
//!
//! - type selectors: `div`
//! - universal selector: `*`
//! - class selectors: `.foo`
//! - ID selectors: `#bar`
//! - compounds: `div.foo#bar`, `*.card`
//! - combinators: descendant (`div p`) and child (`div > p`)
//!
//! Unsupported syntax (rejected with
//! [`CssError::InvalidSelector`](crate::CssError::InvalidSelector)):
//! pseudo-classes and pseudo-elements (`:hover`, `::before`), attribute
//! selectors (`[href]`), and CSS identifier escapes (`\31 23`).
//! Identifiers may contain letters, digits, `-`, `_`, and non-ASCII
//! characters, and must not start with a digit.

use std::collections::HashSet;

use crate::error::CssError;
use crate::model::ElementNode;

/// Relationship between two adjacent compounds inside a selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Combinator {
    /// `a b`: `b` is a descendant of `a` at any depth.
    Descendant,
    /// `a > b`: `b` is a direct child of `a`.
    Child,
}

/// A single simple selector within a compound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SimpleSelector {
    /// `*` — matches any element; contributes nothing to specificity.
    Universal,
    /// `div` — a type selector, matched case-insensitively.
    Tag(String),
    /// `#bar` — an ID selector, matched case-sensitively.
    Id(String),
    /// `.foo` — a class selector, matched case-sensitively.
    Class(String),
}

/// A compound selector: simple selectors with no whitespace between them,
/// e.g. `div.foo#bar`. All of them must match a single element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compound {
    /// Simple selectors in source order.
    pub simple: Vec<SimpleSelector>,
}

/// CSS specificity, stored as the `(ids, classes, tags)` counters from
/// CSS 2.1 and ordered lexicographically: an ID beats any number of
/// classes, and a class beats any number of tags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Specificity {
    /// Count of ID selectors.
    pub ids: u32,
    /// Count of class selectors.
    pub classes: u32,
    /// Count of type selectors.
    pub tags: u32,
}

/// A complex selector: compounds joined by combinators.
///
/// `parts` holds the compounds in source order; the last one is the
/// subject, matched against the element itself. `combinators[i]` links
/// `parts[i]` with `parts[i + 1]`, so `combinators.len() == parts.len() - 1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selector {
    /// Compounds in source order (left to right).
    pub parts: Vec<Compound>,
    /// Combinators between adjacent compounds.
    pub combinators: Vec<Combinator>,
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '-' || c == '_' || (c as u32) > 0x7f
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_' || (c as u32) > 0x7f
}

struct SelCursor<'a> {
    text: &'a str,
    pos: usize,
}

impl<'a> SelCursor<'a> {
    fn new(text: &'a str) -> Self {
        Self { text, pos: 0 }
    }

    fn peek_char(&self) -> Option<char> {
        self.text[self.pos..].chars().next()
    }

    fn bump_char(&mut self) -> Option<char> {
        let c = self.peek_char()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn skip_ws(&mut self) -> bool {
        let start = self.pos;
        while let Some(c) = self.peek_char() {
            if c.is_whitespace() {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
        self.pos != start
    }

    /// Consume an identifier starting at the cursor. Returns `None` when the
    /// next character cannot start an identifier.
    fn take_ident(&mut self) -> Option<String> {
        let first = self.peek_char()?;
        if !is_ident_start(first) {
            return None;
        }
        let start = self.pos;
        self.pos += first.len_utf8();
        while let Some(c) = self.peek_char() {
            if is_ident_char(c) {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
        Some(self.text[start..self.pos].to_string())
    }
}

impl Compound {
    /// Parse one compound selector at the cursor position.
    fn parse(cur: &mut SelCursor) -> Result<Compound, CssError> {
        let mut simple: Vec<SimpleSelector> = Vec::new();
        loop {
            let c = match cur.peek_char() {
                Some(c) => c,
                None => return Err(CssError::InvalidSelector),
            };
            match c {
                '*' => {
                    cur.bump_char();
                    simple.push(SimpleSelector::Universal);
                }
                '.' | '#' => {
                    cur.bump_char();
                    let name = cur.take_ident().ok_or(CssError::InvalidSelector)?;
                    simple.push(if c == '.' {
                        SimpleSelector::Class(name)
                    } else {
                        SimpleSelector::Id(name)
                    });
                }
                // Pseudo-classes and pseudo-elements are not supported.
                ':' => return Err(CssError::InvalidSelector),
                // Attribute selectors are not supported.
                '[' => return Err(CssError::InvalidSelector),
                c if is_ident_start(c) => {
                    let name = cur.take_ident().ok_or(CssError::InvalidSelector)?;
                    simple.push(SimpleSelector::Tag(name));
                }
                _ => return Err(CssError::InvalidSelector),
            }
            // Another simple selector glued directly on (e.g. `.a#b*`)?
            match cur.peek_char() {
                Some('.') | Some('#') | Some('*') => continue,
                // An identifier glued directly after a complete simple
                // selector (e.g. `*div`) is invalid in CSS.
                Some(c) if is_ident_start(c) => return Err(CssError::InvalidSelector),
                _ => break,
            }
        }
        if simple.is_empty() {
            return Err(CssError::InvalidSelector);
        }
        Ok(Compound { simple })
    }

    /// Whether every simple selector in this compound matches the element at
    /// `index`. Out-of-range indexes never match.
    pub fn matches(&self, nodes: &[ElementNode], index: usize) -> bool {
        let Some(node) = nodes.get(index) else {
            return false;
        };
        self.simple.iter().all(|s| match s {
            SimpleSelector::Universal => true,
            SimpleSelector::Tag(t) => node.tag.eq_ignore_ascii_case(t),
            SimpleSelector::Id(id) => node.id.as_deref() == Some(id.as_str()),
            SimpleSelector::Class(c) => node.classes.iter().any(|k| k == c),
        })
    }
}

impl Selector {
    /// Parse a single selector such as `div.foo > p`.
    pub fn parse(text: &str) -> Result<Selector, CssError> {
        let mut cur = SelCursor::new(text);
        let mut parts: Vec<Compound> = Vec::new();
        let mut combinators: Vec<Combinator> = Vec::new();
        let mut pending: Option<Combinator> = None;
        let mut saw_ws = false;
        loop {
            saw_ws |= cur.skip_ws();
            match cur.peek_char() {
                None => break,
                Some('>') => {
                    // A child combinator needs a compound on both sides.
                    if parts.is_empty() || pending.is_some() {
                        return Err(CssError::InvalidSelector);
                    }
                    cur.bump_char();
                    pending = Some(Combinator::Child);
                    saw_ws = false;
                }
                Some(_) => {
                    if !parts.is_empty() {
                        let comb = match pending {
                            Some(c) => c,
                            None if saw_ws => Combinator::Descendant,
                            None => return Err(CssError::InvalidSelector),
                        };
                        combinators.push(comb);
                    }
                    let compound = Compound::parse(&mut cur)?;
                    parts.push(compound);
                    pending = None;
                    saw_ws = false;
                }
            }
        }
        if pending.is_some() {
            // Trailing combinator, e.g. `div >`.
            return Err(CssError::InvalidSelector);
        }
        if parts.is_empty() {
            return Err(CssError::InvalidSelector);
        }
        debug_assert_eq!(combinators.len(), parts.len() - 1);
        Ok(Selector { parts, combinators })
    }

    /// Parse a comma-separated selector list such as `h1, .card, #main`.
    /// Every element of the list must be valid.
    pub fn parse_list(text: &str) -> Result<Vec<Selector>, CssError> {
        text.split(',').map(Selector::parse).collect()
    }

    /// The specificity of this selector, summed over all compounds.
    pub fn specificity(&self) -> Specificity {
        let mut s = Specificity::default();
        for part in &self.parts {
            for simple in &part.simple {
                match simple {
                    SimpleSelector::Universal => {}
                    SimpleSelector::Tag(_) => s.tags += 1,
                    SimpleSelector::Id(_) => s.ids += 1,
                    SimpleSelector::Class(_) => s.classes += 1,
                }
            }
        }
        s
    }

    /// Whether this selector matches the element at `index`.
    ///
    /// The rightmost compound is matched against the element itself; the
    /// remaining compounds are matched against its ancestors (exactly one
    /// step up for [`Combinator::Child`], any number of steps for
    /// [`Combinator::Descendant`]). Matching is iterative with a work stack,
    /// so it backtracks across candidate ancestors and never recurses.
    /// Out-of-range indexes and malformed parent links never panic; a
    /// cyclic parent chain is detected and gives up instead of hanging.
    pub fn matches(&self, nodes: &[ElementNode], index: usize) -> bool {
        let Some(subject) = self.parts.last() else {
            return false;
        };
        if index >= nodes.len() || !subject.matches(nodes, index) {
            return false;
        }
        if self.parts.len() == 1 {
            return true;
        }
        // Work stack of (node index, next compound position to satisfy).
        // Position k means parts[k + 1..] already match; parts[k] must
        // match an ancestor of the current node.
        let start = (index, self.parts.len() - 1);
        let mut stack: Vec<(usize, usize)> = vec![start];
        // Each (node, position) state depends only on the node and the
        // remaining selector prefix, so visiting it once is sufficient.
        // Without this, descendant/child backtracking can revisit the same
        // states exponentially often (especially on cyclic parent chains).
        let mut seen: HashSet<(usize, usize)> = HashSet::new();
        seen.insert(start);
        while let Some((node, k)) = stack.pop() {
            if k == 0 {
                return true;
            }
            let comb = self.combinators[k - 1];
            match comb {
                Combinator::Child => {
                    if let Some(p) = nodes[node].parent {
                        if p < nodes.len()
                            && self.parts[k - 1].matches(nodes, p)
                            && seen.insert((p, k - 1))
                        {
                            stack.push((p, k - 1));
                        }
                    }
                }
                Combinator::Descendant => {
                    let mut cur = nodes[node].parent;
                    let mut steps = 0usize;
                    while let Some(p) = cur {
                        steps += 1;
                        // Cycle guard: a parent chain cannot be longer than
                        // the tree without repeating.
                        if steps > nodes.len() || p >= nodes.len() {
                            break;
                        }
                        if self.parts[k - 1].matches(nodes, p) && seen.insert((p, k - 1)) {
                            stack.push((p, k - 1));
                        }
                        cur = nodes[p].parent;
                    }
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(tag: &str, id: Option<&str>, classes: &[&str], parent: Option<usize>) -> ElementNode {
        ElementNode {
            tag: tag.to_string(),
            id: id.map(|s| s.to_string()),
            classes: classes.iter().map(|s| s.to_string()).collect(),
            parent,
        }
    }

    fn sel(text: &str) -> Selector {
        Selector::parse(text).unwrap_or_else(|e| panic!("failed to parse {text:?}: {e}"))
    }

    fn tag_name(s: &Selector, part: usize) -> Option<String> {
        match s.parts.get(part)?.simple.first()? {
            SimpleSelector::Tag(t) => Some(t.clone()),
            _ => None,
        }
    }

    #[test]
    fn parses_type_selector() {
        let s = sel("div");
        assert_eq!(s.parts.len(), 1);
        assert_eq!(
            s.parts[0].simple,
            vec![SimpleSelector::Tag("div".into())]
        );
        assert_eq!(s.specificity(), Specificity { ids: 0, classes: 0, tags: 1 });
    }

    #[test]
    fn parses_universal_selector() {
        let s = sel("*");
        assert_eq!(s.parts[0].simple, vec![SimpleSelector::Universal]);
        assert_eq!(s.specificity(), Specificity::default());
    }

    #[test]
    fn parses_class_and_id_selectors() {
        let class = sel(".card");
        assert_eq!(
            class.parts[0].simple,
            vec![SimpleSelector::Class("card".into())]
        );
        assert_eq!(class.specificity(), Specificity { ids: 0, classes: 1, tags: 0 });

        let id = sel("#main");
        assert_eq!(id.parts[0].simple, vec![SimpleSelector::Id("main".into())]);
        assert_eq!(id.specificity(), Specificity { ids: 1, classes: 0, tags: 0 });
    }

    #[test]
    fn parses_compound_selector() {
        let s = sel("div.foo#bar");
        assert_eq!(s.parts.len(), 1);
        assert_eq!(
            s.parts[0].simple,
            vec![
                SimpleSelector::Tag("div".into()),
                SimpleSelector::Class("foo".into()),
                SimpleSelector::Id("bar".into()),
            ]
        );
        assert_eq!(s.specificity(), Specificity { ids: 1, classes: 1, tags: 1 });

        let s = sel("*.card");
        assert_eq!(
            s.parts[0].simple,
            vec![SimpleSelector::Universal, SimpleSelector::Class("card".into())]
        );
    }

    #[test]
    fn parses_descendant_combinator() {
        let s = sel("div p");
        assert_eq!(s.parts.len(), 2);
        assert_eq!(s.combinators, vec![Combinator::Descendant]);
        assert_eq!(tag_name(&s, 0).as_deref(), Some("div"));
        assert_eq!(tag_name(&s, 1).as_deref(), Some("p"));
    }

    #[test]
    fn parses_child_combinator_with_and_without_spaces() {
        for text in ["div > p", "div>p", "div  >\t p", "div\n>\np"] {
            let s = sel(text);
            assert_eq!(s.combinators, vec![Combinator::Child], "{text}");
        }
    }

    #[test]
    fn parses_mixed_combinator_chain() {
        let s = sel("div > p span.a");
        assert_eq!(s.parts.len(), 3);
        assert_eq!(
            s.combinators,
            vec![Combinator::Child, Combinator::Descendant]
        );
    }

    #[test]
    fn parses_selector_list() {
        let list = Selector::parse_list("h1, .x, #y").unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].specificity().tags, 1);
        assert_eq!(list[1].specificity().classes, 1);
        assert_eq!(list[2].specificity().ids, 1);
    }

    #[test]
    fn rejects_pseudo_classes_and_elements() {
        for text in [
            "a:hover",
            "p::before",
            "div :active",
            "a::first-line",
            ":root",
            "p:hover.x",
            "*:checked",
        ] {
            assert!(
                matches!(Selector::parse(text), Err(CssError::InvalidSelector)),
                "{text} should be rejected"
            );
        }
    }

    #[test]
    fn rejects_unsupported_or_malformed_selectors() {
        for text in [
            "a[href]",
            "[href]",
            "a >",
            "> p",
            "",
            "   ",
            "div,",
            ",div",
            "a >> b",
            "a > > b",
            "1a",
            ".1x",
            "#1x",
            ",",
            "p!x",
            "p,q r)",
        ] {
            assert!(
                matches!(Selector::parse(text), Err(CssError::InvalidSelector)),
                "{text:?} should be rejected"
            );
            assert!(
                matches!(Selector::parse_list(text), Err(CssError::InvalidSelector)),
                "{text:?} should be rejected in lists too"
            );
        }
    }

    #[test]
    fn specificity_counts_across_compounds() {
        let s = sel("div.foo#bar p");
        assert_eq!(s.specificity(), Specificity { ids: 1, classes: 1, tags: 2 });
    }

    #[test]
    fn specificity_orders_like_the_css_tuple() {
        let id = Specificity { ids: 1, classes: 0, tags: 0 };
        let classes = Specificity { ids: 0, classes: 10, tags: 0 };
        let tags = Specificity { ids: 0, classes: 0, tags: 10 };
        assert!(id > classes);
        assert!(classes > tags);
        assert!(tags < classes);
        assert!(classes < id);
    }

    // ---- matching ---------------------------------------------------------

    fn tree() -> Vec<ElementNode> {
        vec![
            node("html", None, &[], None),               // 0
            node("body", None, &[], Some(0)),             // 1
            node("div", Some("a"), &["wrap"], Some(1)),   // 2
            node("p", None, &["note"], Some(2)),          // 3
            node("span", None, &[], Some(3)),              // 4
            node("section", None, &[], Some(1)),          // 5
            node("p", None, &[], Some(5)),                 // 6
        ]
    }

    #[test]
    fn matches_type_selector_case_insensitively() {
        let t = tree();
        assert!(sel("P").matches(&t, 3));
        assert!(sel("p").matches(&t, 3));
        assert!(!sel("span").matches(&t, 3));
    }

    #[test]
    fn matches_id_and_classes() {
        let t = tree();
        assert!(sel("#a").matches(&t, 2));
        assert!(sel(".wrap").matches(&t, 2));
        assert!(sel("div.wrap#a").matches(&t, 2));
        assert!(!sel("#a").matches(&t, 3));
        assert!(!sel(".wrap").matches(&t, 3));
        assert!(sel(".note").matches(&t, 3));
        // Classes and IDs are case-sensitive.
        let caps = vec![node("div", Some("A"), &["Wrap"], None)];
        assert!(!sel("#a").matches(&caps, 0));
        assert!(!sel(".wrap").matches(&caps, 0));
        assert!(sel("#A").matches(&caps, 0));
    }

    #[test]
    fn universal_matches_every_element() {
        let t = tree();
        for i in 0..t.len() {
            assert!(sel("*").matches(&t, i), "index {i}");
        }
    }

    #[test]
    fn matches_descendant_at_any_depth() {
        let t = tree();
        assert!(sel("div p").matches(&t, 3)); // direct child
        assert!(sel("div span").matches(&t, 4)); // grandchild
        assert!(sel("html p").matches(&t, 3)); // distant ancestor
        assert!(!sel("section p").matches(&t, 3)); // p(3) not inside section
        assert!(sel("section p").matches(&t, 6));
    }

    #[test]
    fn matches_child_combinator_only_for_direct_children() {
        let t = tree();
        assert!(sel("div > p").matches(&t, 3));
        assert!(!sel("div > span").matches(&t, 4)); // grandchild
        assert!(sel("div > p span").matches(&t, 4)); // mixed chain
        assert!(!sel("section > span").matches(&t, 4));
        assert!(!sel("body > span").matches(&t, 4));
    }

    #[test]
    fn matches_requires_the_whole_ancestor_chain() {
        let t = tree();
        assert!(sel("html div p span").matches(&t, 4));
        assert!(!sel("html div p span").matches(&t, 6));
        assert!(!sel("div q").matches(&t, 3));
    }

    #[test]
    fn matches_out_of_range_index_and_root_nodes() {
        let t = tree();
        assert!(!sel("p").matches(&t, 999));
        assert!(!sel("html p").matches(&t, 0)); // root has no ancestors
        assert!(sel("html").matches(&t, 0));
    }

    #[test]
    fn child_combinator_backtracks_across_candidate_ancestors() {
        // 4:c -> 3:b(child of 2:x, dead end) -> 2:x -> 1:b(child of 0:a)
        let t = vec![
            node("a", None, &[], None),     // 0
            node("b", None, &[], Some(0)),  // 1
            node("x", None, &[], Some(1)),  // 2
            node("b", None, &[], Some(2)),  // 3
            node("c", None, &[], Some(3)),  // 4
        ];
        // The nearest `b` ancestor is a child of `x`, not `a`; matching must
        // fall back to the farther `b` at index 1.
        assert!(sel("a > b c").matches(&t, 4));

        let bad = vec![
            node("x", None, &[], None),     // 0
            node("b", None, &[], Some(0)),  // 1
            node("x", None, &[], Some(1)),  // 2
            node("b", None, &[], Some(2)),  // 3
            node("c", None, &[], Some(3)),  // 4
        ];
        assert!(!sel("a > b c").matches(&bad, 4));
    }

    #[test]
    fn cyclic_parent_links_terminate() {
        let t = vec![
            node("y", None, &[], Some(1)),
            node("x", None, &[], Some(0)),
        ];
        assert!(sel("x y").matches(&t, 0));
        // Walks the cycle without hanging, then gives up.
        assert!(!sel("q y").matches(&t, 0));
    }

    #[test]
    fn long_descendant_selector_on_cycle_does_not_blow_up() {
        let t = vec![
            node("a", None, &[], Some(1)),
            node("a", None, &[], Some(0)),
        ];
        // The leading `q` can never match, so matching must explore every
        // ancestor combination before failing; deduplicating (node, position)
        // states keeps this linear instead of exponential.
        let mut text = String::from("q");
        for _ in 0..48 {
            text.push_str(" a");
        }
        let s = sel(&text);
        assert_eq!(s.parts.len(), 49);
        assert!(!s.matches(&t, 0));

        // A valid match through the same cycle still succeeds.
        let mut ok_text = String::from("a");
        for _ in 0..48 {
            ok_text.push_str(" a");
        }
        assert!(sel(&ok_text).matches(&t, 0));
    }

    #[test]
    fn out_of_range_parent_indices_do_not_panic() {
        let t = vec![
            node("y", None, &[], Some(7)),  // dangling parent
            node("q", None, &[], Some(0)),
        ];
        assert!(!sel("q y").matches(&t, 0));
    }

    #[test]
    fn unicode_identifiers_parse_and_match() {
        let s = sel(".বাংলা");
        assert_eq!(
            s.parts[0].simple,
            vec![SimpleSelector::Class("বাংলা".into())]
        );
        let t = vec![node("p", None, &["বাংলা"], None)];
        assert!(s.matches(&t, 0));
        assert!(sel("p.বাংলা").matches(&t, 0));
    }
}
