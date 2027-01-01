//! # alphex-css
//!
//! Minimal, dependency-free CSS style engine for the Blood Browser:
//! stylesheet parsing, selector matching against a flat element tree, and a
//! simple cascade. It is the foundation a layout engine can build on and
//! intentionally contains no layout, no value computation, and no I/O.
//!
//! ## Example
//!
//! ```
//! use alphex_css::{computed_style, parse_stylesheet, CssLimits, ElementNode};
//!
//! let sheet = parse_stylesheet(
//!     "p.note { color: red !important } p { color: blue }",
//!     &CssLimits::default(),
//! )
//! .unwrap();
//!
//! let nodes = vec![ElementNode {
//!     tag: "p".into(),
//!     id: None,
//!     classes: vec!["note".into()],
//!     parent: None,
//! }];
//!
//! let style = computed_style(&sheet, &nodes, 0);
//! assert_eq!(style, vec![("color".to_string(), "red".to_string())]);
//! ```
//!
//! ## Supported syntax
//!
//! - Rules: `selector-list { property: value; ... }`; the trailing semicolon
//!   is optional and empty declarations (`;;`) are ignored.
//! - Selectors: type (`div`), universal (`*`), class (`.foo`), id (`#bar`),
//!   compounds (`div.foo#bar`), descendant (`div p`), and child (`div > p`),
//!   plus comma-separated selector lists.
//! - Declarations: `!important` (case-insensitive), values with quoted
//!   strings (backslash escapes, embedded `;`/`}`) and parentheses
//!   (`url(...)`, `rgb(...)` with embedded `;`).
//! - At-rules are skipped safely: statement at-rules end at `;`, block
//!   at-rules are skipped with balanced (possibly nested) braces.
//!
//! ## Limitations (documented)
//!
//! - No pseudo-classes or pseudo-elements (`:hover`, `::before`) and no
//!   attribute selectors (`[href]`); both are rejected with
//!   [`InvalidSelector`](CssError::InvalidSelector). No identifier escapes.
//! - Comments are stripped in a pre-pass (each becomes a single space), even
//!   inside quoted strings (strict CSS keeps `/* ... */` inside strings
//!   literal).
//! - At-rule bodies are never interpreted: no `@media` conditions, no
//!   `@import` loading, no `@keyframes`, no cascade layers.
//! - The cascade covers author rules only: no user-agent stylesheet, no
//!   user origin, no inheritance, no shorthand expansion.
//! - Values are stored as raw text; tags match case-insensitively (ASCII),
//!   while classes and ids are case-sensitive.
//! - Parsing is strict: malformed input produces an error for the whole
//!   stylesheet rather than dropping rules. The only recovery is skipped
//!   at-rules, ignored empty declarations, and ignored stray top-level
//!   semicolons.
//! - [`CssLimits`] bounds input size, rule count, declarations per rule, and
//!   value length; a value over the limit is reported as
//!   [`InvalidDeclaration`](CssError::InvalidDeclaration).

pub mod cascade;
pub mod error;
pub mod limits;
pub mod model;
pub mod parser;
pub mod selector;

pub use cascade::computed_style;
pub use error::CssError;
pub use limits::CssLimits;
pub use model::{Declaration, ElementNode, StyleRule, Stylesheet};
pub use parser::parse_stylesheet;
pub use selector::{Combinator, Compound, Selector, SimpleSelector, Specificity};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_api_smoke_test() {
        // Exercise the whole pipeline through the re-exported root API.
        let css = "/* comment */ .card > p { color: red !important; margin: 0 } p { color: blue }";
        let sheet = parse_stylesheet(css, &CssLimits::default()).unwrap();
        assert_eq!(sheet.rules.len(), 2);

        let nodes = vec![
            ElementNode {
                tag: "div".into(),
                id: None,
                classes: vec!["card".into()],
                parent: None,
            },
            ElementNode {
                tag: "p".into(),
                id: None,
                classes: vec![],
                parent: Some(0),
            },
        ];

        assert!(sheet.rules[0].selectors[0].matches(&nodes, 1));
        assert_eq!(
            sheet.rules[0].selectors[0].specificity(),
            Specificity { ids: 0, classes: 1, tags: 1 }
        );

        let style = computed_style(&sheet, &nodes, 1);
        // `color` wins through the important declaration (source order 0),
        // so it comes first in the winning-order output.
        assert_eq!(style, vec![("color".into(), "red".into()), ("margin".into(), "0".into())]);
    }

    #[test]
    fn all_errors_are_reachable_through_the_public_api() {
        let limits = CssLimits::default();
        assert!(matches!(
            parse_stylesheet("/* open", &limits),
            Err(CssError::UnterminatedComment)
        ));
        assert!(matches!(
            parse_stylesheet("p { a: \"x }", &limits),
            Err(CssError::UnterminatedString)
        ));
        assert!(matches!(parse_stylesheet("p", &limits), Err(CssError::InvalidRule)));
        assert!(matches!(
            parse_stylesheet("p:hover { a: b }", &limits),
            Err(CssError::InvalidSelector)
        ));
        assert!(matches!(
            parse_stylesheet("p { a: }", &limits),
            Err(CssError::InvalidDeclaration)
        ));
        let tiny = CssLimits { max_input_bytes: 2, ..CssLimits::default() };
        assert!(matches!(
            parse_stylesheet("p { a: b }", &tiny),
            Err(CssError::InputTooLarge)
        ));
        let one_rule = CssLimits { max_rules: 1, ..CssLimits::default() };
        assert!(matches!(
            parse_stylesheet("p { a: b } q { c: d }", &one_rule),
            Err(CssError::TooManyRules)
        ));
        let one_decl = CssLimits { max_declarations_per_rule: 1, ..CssLimits::default() };
        assert!(matches!(
            parse_stylesheet("p { a: b; c: d }", &one_decl),
            Err(CssError::TooManyDeclarations)
        ));
    }
}
