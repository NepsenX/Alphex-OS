//! Stylesheet parsing: comment stripping, rule scanning, and declaration
//! extraction.
//!
//! The parser is deliberately strict: apart from the documented recovery
//! cases (skipped at-rules, ignored empty declarations, ignored stray
//! top-level semicolons) any malformed input produces an error instead of
//! silently dropping rules.
//!
//! Parsing order and error precedence:
//!
//! 1. `CssLimits::max_input_bytes` is checked first
//!    ([`CssError::InputTooLarge`]).
//! 2. Comments are stripped in a single pre-pass (each comment is replaced
//!    by a single space, so `div/*c*/p` stays a descendant selector).
//!    **Simplification:** unlike strict CSS, `/* ... */` is stripped even
//!    inside quoted strings.
//! 3. Rules are scanned left to right; a `/*` without `*/` anywhere fails
//!    with [`CssError::UnterminatedComment`] before any rule is parsed.
//!
//! Values may contain quoted strings and parentheses; `;` and `}` inside
//! them do not terminate the declaration or the block. At-rules are skipped
//! (balanced braces for block at-rules, up to `;` for statement at-rules)
//! and never interpreted.

use std::borrow::Cow;

use crate::error::CssError;
use crate::limits::CssLimits;
use crate::model::{Declaration, StyleRule, Stylesheet};
use crate::selector::Selector;

/// Parse a stylesheet under the given limits.
///
/// The returned rules keep source order. Property names are lowercased;
/// values are trimmed but otherwise verbatim (quotes included).
pub fn parse_stylesheet(input: &str, limits: &CssLimits) -> Result<Stylesheet, CssError> {
    if input.len() > limits.max_input_bytes {
        return Err(CssError::InputTooLarge);
    }
    let cleaned = strip_comments(input)?;
    let cleaned: &str = &cleaned;
    let mut p = Cursor { text: cleaned, pos: 0 };
    let mut rules: Vec<StyleRule> = Vec::new();
    loop {
        p.skip_ws();
        match p.peek_char() {
            None => break,
            // Stray top-level semicolons are ignored (CSS error recovery).
            Some(';') => {
                p.bump_char();
            }
            Some('@') => skip_at_rule(&mut p)?,
            // A block without a selector, or a stray close brace.
            Some('{') | Some('}') => return Err(CssError::InvalidRule),
            Some(_) => {
                let selectors = scan_selectors(&mut p)?;
                let declarations = scan_declarations(&mut p, limits)?;
                if rules.len() >= limits.max_rules {
                    return Err(CssError::TooManyRules);
                }
                rules.push(StyleRule { selectors, declarations });
            }
        }
    }
    Ok(Stylesheet { rules })
}

/// Replace every `/* ... */` comment with a single space (comments act as
/// token separators, so `div/*c*/p` becomes the descendant selector
/// `div p`). An unterminated comment is an error.
fn strip_comments(input: &str) -> Result<Cow<'_, str>, CssError> {
    if !input.contains("/*") {
        return Ok(Cow::Borrowed(input));
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find("*/") {
            Some(end) => {
                out.push(' ');
                rest = &after[end + 2..];
            }
            None => return Err(CssError::UnterminatedComment),
        }
    }
    out.push_str(rest);
    Ok(Cow::Owned(out))
}

struct Cursor<'a> {
    text: &'a str,
    pos: usize,
}

impl Cursor<'_> {
    fn eof(&self) -> bool {
        self.pos >= self.text.len()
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
}

/// Scan the selector list of a rule up to its `{` (consumed).
fn scan_selectors(p: &mut Cursor) -> Result<Vec<Selector>, CssError> {
    let start = p.pos;
    loop {
        match p.peek_char() {
            None => return Err(CssError::InvalidRule), // EOF before `{`
            Some('{') => break,
            // Structural characters where a selector cannot appear.
            Some('}') | Some('@') | Some(';') => return Err(CssError::InvalidRule),
            Some(_) => {
                p.bump_char();
            }
        }
    }
    let text = &p.text[start..p.pos];
    p.bump_char(); // `{`
    Selector::parse_list(text)
}

/// Scan a declaration block. The opening `{` has already been consumed;
/// this consumes through the closing `}`.
fn scan_declarations(p: &mut Cursor, limits: &CssLimits) -> Result<Vec<Declaration>, CssError> {
    let mut decls: Vec<Declaration> = Vec::new();
    loop {
        p.skip_ws();
        match p.peek_char() {
            None => return Err(CssError::InvalidRule), // EOF: block never closed
            Some('}') => {
                p.bump_char();
                break;
            }
            // Empty declaration between separators: ignored.
            Some(';') => {
                p.bump_char();
                continue;
            }
            Some(_) => {}
        }
        // Property name, up to the first ':'.
        let prop_start = p.pos;
        loop {
            match p.peek_char() {
                None => return Err(CssError::InvalidRule),
                Some(':') => break,
                // A block can end before a property is complete, but the
                // property region itself may not contain other structural
                // characters.
                Some(';') | Some('}') | Some('{') => {
                    return Err(CssError::InvalidDeclaration)
                }
                Some(_) => {
                    p.bump_char();
                }
            }
        }
        let property = normalize_property(&p.text[prop_start..p.pos])?;
        p.bump_char(); // ':'
        let (raw_value, terminator) = scan_value(p)?;
        let (value, important) = split_important(raw_value);
        if value.is_empty() {
            return Err(CssError::InvalidDeclaration);
        }
        if value.len() > limits.max_value_len {
            return Err(CssError::InvalidDeclaration);
        }
        if decls.len() >= limits.max_declarations_per_rule {
            return Err(CssError::TooManyDeclarations);
        }
        decls.push(Declaration { property, value, important });
        if terminator == '}' {
            break;
        }
    }
    Ok(decls)
}

/// Validate a property name and lowercase it. Valid names start with a
/// letter, `-`, or `_` and contain only letters, digits, `-`, and `_`
/// (so vendor prefixes like `-moz-` and custom properties like `--x` work).
fn normalize_property(text: &str) -> Result<String, CssError> {
    let lower = text.trim().to_lowercase();
    let mut chars = lower.chars();
    match chars.next() {
        None => return Err(CssError::InvalidDeclaration),
        Some(first) if !(first.is_alphabetic() || first == '-' || first == '_') => {
            return Err(CssError::InvalidDeclaration);
        }
        Some(_) => {}
    }
    if !chars.all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
        return Err(CssError::InvalidDeclaration);
    }
    Ok(lower)
}

/// Scan a declaration value up to the terminating `;` or `}` (which is
/// consumed). Semicolons and braces inside quoted strings or parentheses do
/// not terminate the value. Returns the trimmed raw value and the
/// terminator character.
fn scan_value(p: &mut Cursor) -> Result<(String, char), CssError> {
    let start = p.pos;
    let mut paren_depth: usize = 0;
    loop {
        match p.peek_char() {
            None => return Err(CssError::InvalidRule), // EOF inside the block
            Some(c @ ('"' | '\'')) => {
                p.bump_char();
                scan_string(p, c)?;
            }
            Some('(') => {
                paren_depth += 1;
                p.bump_char();
            }
            Some(')') => {
                paren_depth = paren_depth.saturating_sub(1);
                p.bump_char();
            }
            Some(c @ (';' | '}')) if paren_depth == 0 => {
                let value = p.text[start..p.pos].trim().to_string();
                p.bump_char();
                return Ok((value, c));
            }
            // ';' inside parentheses (e.g. inside url(...)): literal.
            Some(';') => {
                p.bump_char();
            }
            // '}' while parentheses are still open: malformed value.
            Some('}') => return Err(CssError::InvalidDeclaration),
            Some('{') => return Err(CssError::InvalidDeclaration),
            Some(_) => {
                p.bump_char();
            }
        }
    }
}

/// Consume a quoted string starting just after the opening `quote`.
/// Backslash escapes the next character (so a quote can be embedded) and a
/// backslash before the end of a line is a line continuation.
fn scan_string(p: &mut Cursor, quote: char) -> Result<(), CssError> {
    loop {
        match p.peek_char() {
            None => return Err(CssError::UnterminatedString),
            Some('\\') => {
                p.bump_char();
                if !p.eof() {
                    p.bump_char();
                }
            }
            Some(c) if c == quote => {
                p.bump_char();
                return Ok(());
            }
            Some(_) => {
                p.bump_char();
            }
        }
    }
}

/// Skip an at-rule without interpreting it (documented limitation).
///
/// - Statement at-rules (`@import ...;`, `@charset ...;`) end at their
///   semicolon.
/// - Block at-rules (`@media ... { ... }`) are skipped with balanced braces,
///   including nested rules and nested at-rules inside them.
///
/// Quoted strings inside at-rules are respected so that braces or
/// semicolons inside them do not confuse the scan.
fn skip_at_rule(p: &mut Cursor) -> Result<(), CssError> {
    p.bump_char(); // '@'
    loop {
        match p.peek_char() {
            None => return Err(CssError::InvalidRule),
            Some(c @ ('"' | '\'')) => {
                p.bump_char();
                scan_string(p, c)?;
            }
            Some(';') => {
                p.bump_char();
                return Ok(());
            }
            Some('{') => {
                p.bump_char();
                let mut depth: usize = 1;
                loop {
                    match p.peek_char() {
                        None => return Err(CssError::InvalidRule),
                        Some(c @ ('"' | '\'')) => {
                            p.bump_char();
                            scan_string(p, c)?;
                        }
                        Some('{') => {
                            depth += 1;
                            p.bump_char();
                        }
                        Some('}') => {
                            p.bump_char();
                            depth -= 1;
                            if depth == 0 {
                                return Ok(());
                            }
                        }
                        Some(_) => {
                            p.bump_char();
                        }
                    }
                }
            }
            Some(_) => {
                p.bump_char();
            }
        }
    }
}

/// Strip a trailing `!important` (case-insensitive, optional whitespace
/// after the `!`) from a value. Returns the cleaned value and the flag.
fn split_important(value: String) -> (String, bool) {
    let mut important = false;
    // Track the end of the remaining prefix instead of reallocating it on
    // every stripped `!important`; repeated flags must stay linear overall.
    let mut end = value.len();
    loop {
        let trimmed = value[..end].trim_end();
        match trimmed.rfind('!') {
            Some(i) => {
                let tail = trimmed[i + 1..].trim();
                if tail.eq_ignore_ascii_case("important") {
                    important = true;
                    end = i;
                } else {
                    break;
                }
            }
            None => break,
        }
    }
    (value[..end].trim_end().to_string(), important)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selector::{Combinator, SimpleSelector};

    fn default_limits() -> CssLimits {
        CssLimits::default()
    }

    fn parse(src: &str) -> Stylesheet {
        parse_stylesheet(src, &default_limits())
            .unwrap_or_else(|e| panic!("failed to parse {src:?}: {e}"))
    }

    fn first_simple(sheet: &Stylesheet, sel: usize) -> SimpleSelector {
        sheet.rules[0].selectors[sel].parts[0].simple[0].clone()
    }

    #[test]
    fn parses_simple_rule() {
        let sheet = parse("div { color: red; }");
        assert_eq!(sheet.rules.len(), 1);
        let rule = &sheet.rules[0];
        assert_eq!(rule.selectors.len(), 1);
        assert_eq!(rule.declarations.len(), 1);
        assert_eq!(rule.declarations[0].property, "color");
        assert_eq!(rule.declarations[0].value, "red");
        assert!(!rule.declarations[0].important);
    }

    #[test]
    fn lowercases_property_but_preserves_value_case() {
        let sheet = parse("DIV { COLOR: Red; }");
        let d = &sheet.rules[0].declarations[0];
        assert_eq!(d.property, "color");
        assert_eq!(d.value, "Red");
    }

    #[test]
    fn parses_multiple_selectors() {
        let sheet = parse("h1, p, .card { margin: 0 }");
        assert_eq!(sheet.rules[0].selectors.len(), 3);
        assert_eq!(first_simple(&sheet, 0), SimpleSelector::Tag("h1".into()));
        assert_eq!(first_simple(&sheet, 1), SimpleSelector::Tag("p".into()));
        assert_eq!(first_simple(&sheet, 2), SimpleSelector::Class("card".into()));
    }

    #[test]
    fn parses_multiple_declarations_and_optional_trailing_semicolon() {
        let sheet = parse("p { a: 1; b: 2 }");
        let d = &sheet.rules[0].declarations;
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].property.as_str(), d[0].value.as_str()), ("a", "1"));
        assert_eq!((d[1].property.as_str(), d[1].value.as_str()), ("b", "2"));

        let sheet = parse("p { a: 1; b: 2; }");
        assert_eq!(sheet.rules[0].declarations.len(), 2);
    }

    #[test]
    fn ignores_empty_declarations() {
        let sheet = parse("p { ; ; color: red;; }");
        assert_eq!(sheet.rules[0].declarations.len(), 1);
        assert_eq!(sheet.rules[0].declarations[0].property, "color");
    }

    #[test]
    fn empty_rule_is_valid() {
        let sheet = parse("p {}");
        assert_eq!(sheet.rules.len(), 1);
        assert!(sheet.rules[0].declarations.is_empty());
    }

    #[test]
    fn parses_multiple_rules_with_comments_between() {
        let src = "/* header */ p { color: red } /* mid */ div { a: b } /* tail */";
        let sheet = parse(src);
        assert_eq!(sheet.rules.len(), 2);
        assert_eq!(first_simple(&sheet, 0), SimpleSelector::Tag("p".into()));
    }

    #[test]
    fn strips_comment_inside_value() {
        let sheet = parse("p { color: /* keep */ red; }");
        assert_eq!(sheet.rules[0].declarations[0].value, "red");
    }

    #[test]
    fn strips_comment_inside_string_value() {
        // Documented simplification: comments are stripped (replaced by a
        // single space) even inside strings.
        let sheet = parse("p { content: \"a/*x*/b\"; }");
        assert_eq!(sheet.rules[0].declarations[0].value, "\"a b\"");
    }

    #[test]
    fn comment_acts_as_token_separator() {
        // `div/*c*/p` is a descendant selector, not `divp`.
        let sheet = parse("div/*c*/p { color: red }");
        let s = &sheet.rules[0].selectors[0];
        assert_eq!(s.combinators, vec![Combinator::Descendant]);
        assert_eq!(s.parts.len(), 2);
    }

    #[test]
    fn parses_important_flag() {
        for (src, expected_value) in [
            ("p { color: red !important; }", "red"),
            ("p { color: red !IMPORTANT; }", "red"),
            ("p { color: red !Important; }", "red"),
            ("p { color: red!important }", "red"),
            ("p { color: red ! important; }", "red"),
            ("p { color: red !important !important; }", "red"),
        ] {
            let sheet = parse(src);
            let d = &sheet.rules[0].declarations[0];
            assert!(d.important, "{src}");
            assert_eq!(d.value, expected_value, "{src}");
        }
    }

    #[test]
    fn repeated_important_suffixes_strip_in_linear_time() {
        // Many repeated `!important` suffixes must be stripped without
        // repeatedly reallocating the entire value prefix.
        let mut src = String::from("p { color: red");
        for _ in 0..50_000 {
            src.push_str(" !important");
        }
        src.push_str(" }");
        let sheet = parse(&src);
        let d = &sheet.rules[0].declarations[0];
        assert!(d.important);
        assert_eq!(d.value, "red");

        // A trailing `!important`-lookalike that is not a suffix stays intact.
        let sheet = parse("p { color: red !importantx !important }");
        let d = &sheet.rules[0].declarations[0];
        assert!(d.important);
        assert_eq!(d.value, "red !importantx");
    }

    #[test]
    fn keeps_exclamation_inside_string_literal() {
        let sheet = parse("p { content: \"!important\"; }");
        let d = &sheet.rules[0].declarations[0];
        assert!(!d.important);
        assert_eq!(d.value, "\"!important\"");
    }

    #[test]
    fn semicolon_inside_quotes_does_not_split() {
        let sheet = parse("p { content: \"a;b\"; color: red }");
        let d = &sheet.rules[0].declarations;
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].value, "\"a;b\"");
        assert_eq!(d[1].property, "color");
    }

    #[test]
    fn brace_inside_quotes_does_not_close_block() {
        let sheet = parse("p { content: \"}\"; color: red }");
        let d = &sheet.rules[0].declarations;
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].value, "\"}\"");
    }

    #[test]
    fn escaped_quote_inside_string() {
        let sheet = parse(r#"p { content: "a\"b"; color: red }"#);
        let d = &sheet.rules[0].declarations;
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].value, r#""a\"b""#);
    }

    #[test]
    fn semicolon_inside_parentheses_does_not_split() {
        let sheet = parse("p { background: url(a;b.png); color: rgb(1, 2, 3) }");
        let d = &sheet.rules[0].declarations;
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].value, "url(a;b.png)");
        assert_eq!(d[1].value, "rgb(1, 2, 3)");
    }

    #[test]
    fn parentheses_in_values() {
        let sheet = parse("p { color: rgb(1, 2, 3); font: 12px/1.5 serif }");
        let d = &sheet.rules[0].declarations;
        assert_eq!(d[0].value, "rgb(1, 2, 3)");
        assert_eq!(d[1].value, "12px/1.5 serif");
    }

    #[test]
    fn skips_block_at_rules_with_nested_braces() {
        let src = "@media (max-width: 600px) { p { color: red } @supports (x) { div { a: b } } } q { x: y }";
        let sheet = parse(src);
        assert_eq!(sheet.rules.len(), 1);
        assert_eq!(first_simple(&sheet, 0), SimpleSelector::Tag("q".into()));
    }

    #[test]
    fn skips_statement_at_rules() {
        let src = "@import \"weird;{}.css\"; @charset \"utf-8\"; @unknown; p { color: red }";
        let sheet = parse(src);
        assert_eq!(sheet.rules.len(), 1);
        assert_eq!(sheet.rules[0].declarations[0].value, "red");
    }

    #[test]
    fn at_rule_before_first_rule_and_after_last() {
        let sheet = parse("@charset \"utf-8\"; p { a: b } @media all { q { c: d } }");
        assert_eq!(sheet.rules.len(), 1);
        assert_eq!(sheet.rules[0].declarations[0].property, "a");
    }

    #[test]
    fn unterminated_comment_is_an_error() {
        for src in ["/* nope", "p { } /* x", "/* a */ /* b"] {
            assert!(
                matches!(parse_stylesheet(src, &default_limits()), Err(CssError::UnterminatedComment)),
                "{src:?}"
            );
        }
    }

    #[test]
    fn unterminated_string_is_an_error() {
        for src in [
            "p { content: \"abc }",
            "p { font-family: 'Arial }",
            r#"p { content: "abc\" "#,
        ] {
            assert!(
                matches!(parse_stylesheet(src, &default_limits()), Err(CssError::UnterminatedString)),
                "{src:?}"
            );
        }
    }

    #[test]
    fn missing_opening_brace_is_invalid_rule() {
        for src in ["div p", "div p { a: b } div", "p { a: b } q"] {
            assert!(
                matches!(parse_stylesheet(src, &default_limits()), Err(CssError::InvalidRule)),
                "{src:?}"
            );
        }
    }

    #[test]
    fn stray_structural_characters_are_invalid_rule() {
        for src in [
            "}",
            "{ color: red }",
            "p { a: b } }",
            "p { a: b } } q { c: d }",
            "{{",
            "p; q { a: b }",
        ] {
            assert!(
                matches!(parse_stylesheet(src, &default_limits()), Err(CssError::InvalidRule)),
                "{src:?}"
            );
        }
    }

    #[test]
    fn unterminated_block_is_invalid_rule() {
        for src in ["p { color: red", "p {", "p { color: rgb(1, 2", "@media x { p { a: b }", "@media"] {
            assert!(
                matches!(parse_stylesheet(src, &default_limits()), Err(CssError::InvalidRule)),
                "{src:?}"
            );
        }
    }

    #[test]
    fn invalid_declarations_are_errors() {
        for src in [
            "p { color: ; }",
            "p { color: }",
            "p { : red; }",
            "p { 1color: red; }",
            "p { co$or: red; }",
            "p { color: !important; }",
            "p { color: rgb(1; }",
        ] {
            assert!(
                matches!(parse_stylesheet(src, &default_limits()), Err(CssError::InvalidDeclaration)),
                "{src:?}"
            );
        }
    }

    #[test]
    fn vendor_prefixed_and_custom_properties_are_valid() {
        let sheet = parse("p { -moz-box: x; --custom: y }");
        let d = &sheet.rules[0].declarations;
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].property, "-moz-box");
        assert_eq!(d[1].property, "--custom");
    }

    #[test]
    fn invalid_selectors_in_rules_are_errors() {
        for src in [
            "p:hover { color: red }",
            "a[href] { a: b }",
            "div,,p { a: b }",
            ",p { a: b }",
            "p, { a: b }",
        ] {
            assert!(
                matches!(parse_stylesheet(src, &default_limits()), Err(CssError::InvalidSelector)),
                "{src:?}"
            );
        }
    }

    #[test]
    fn enforces_input_size_limit() {
        let limits = CssLimits { max_input_bytes: 10, ..CssLimits::default() };
        let exact = "p { a: b }";
        assert_eq!(exact.len(), 10);
        assert!(parse_stylesheet(exact, &limits).is_ok());
        assert!(matches!(
            parse_stylesheet(&(exact.to_string() + " "), &limits),
            Err(CssError::InputTooLarge)
        ));
    }

    #[test]
    fn enforces_rule_count_limit() {
        let limits = CssLimits { max_rules: 1, ..CssLimits::default() };
        assert!(parse_stylesheet("p { a: b }", &limits).is_ok());
        assert!(matches!(
            parse_stylesheet("p { a: b } div { c: d }", &limits),
            Err(CssError::TooManyRules)
        ));
        let zero = CssLimits { max_rules: 0, ..CssLimits::default() };
        assert!(matches!(
            parse_stylesheet("p { a: b }", &zero),
            Err(CssError::TooManyRules)
        ));
    }

    #[test]
    fn enforces_declaration_count_limit() {
        let limits = CssLimits { max_declarations_per_rule: 2, ..CssLimits::default() };
        assert!(parse_stylesheet("p { a: 1; b: 2 }", &limits).is_ok());
        assert!(matches!(
            parse_stylesheet("p { a: 1; b: 2; c: 3 }", &limits),
            Err(CssError::TooManyDeclarations)
        ));
    }

    #[test]
    fn enforces_value_length_limit() {
        let limits = CssLimits { max_value_len: 3, ..CssLimits::default() };
        assert!(parse_stylesheet("p { a: abc }", &limits).is_ok());
        assert!(matches!(
            parse_stylesheet("p { a: abcd }", &limits),
            Err(CssError::InvalidDeclaration)
        ));
        // `!important` is removed before the length check.
        assert!(parse_stylesheet("p { a: abc !important }", &limits).is_ok());
    }

    #[test]
    fn empty_and_whitespace_only_inputs_are_ok() {
        for src in ["", "   ", "\n\t\n"] {
            let sheet = parse_stylesheet(src, &default_limits()).unwrap();
            assert!(sheet.rules.is_empty(), "{src:?}");
        }
    }

    #[test]
    fn stray_top_level_semicolons_are_ignored() {
        let sheet = parse("; p { a: b };");
        assert_eq!(sheet.rules.len(), 1);
    }

    #[test]
    fn multiple_rules_with_newlines() {
        let src = "html {\n  background: white;\n}\nbody {\n  color: black;\n}\n";
        let sheet = parse(src);
        assert_eq!(sheet.rules.len(), 2);
        assert_eq!(sheet.rules[0].declarations[0].value, "white");
        assert_eq!(sheet.rules[1].declarations[0].value, "black");
    }

    #[test]
    fn descendant_and_child_selectors_in_stylesheet() {
        let sheet = parse("div > p { color: red }");
        assert_eq!(sheet.rules[0].selectors[0].combinators, vec![Combinator::Child]);
        let sheet = parse("div p { color: red }");
        assert_eq!(sheet.rules[0].selectors[0].combinators, vec![Combinator::Descendant]);
    }

    #[test]
    fn parses_unicode_content() {
        let src = "p { content: \"হ্যালো\"; font-family: বাংলা }";
        let sheet = parse(src);
        let d = &sheet.rules[0].declarations;
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].value, "\"হ্যালো\"");
        assert_eq!(d[1].value, "বাংলা");
    }

    #[test]
    fn truncated_and_odd_inputs_never_panic() {
        let nasty = "p { color: red } @media (x) { a { b: \"c;}\" } } .x > #y { content: \"/*\" } /* c */ q[1] { } r:hover { } } }";
        // Every prefix (at char boundaries only; slicing a str mid-char would
        // itself panic, so use get()).
        for end in 0..=nasty.len() {
            if let Some(prefix) = nasty.get(..end) {
                let _ = parse_stylesheet(prefix, &default_limits());
            }
        }
        for garbage in [
            "{", "}", "{}", "}}", "{{{", "@", "@;", "@media", "@media {", "/*", "*/", "\"", "'",
            "p{content:\"}", "p {}", "p {", "p { ; }", "p { : }", "()", "url(", "p{a:url(x",
            "p{a:b(}", "p{a:rgb(1}", "\u{0}", "p{a:\u{1F600}}", "\u{1F600}{a:b}", "p{}@",
        ] {
            let _ = parse_stylesheet(garbage, &default_limits());
        }
    }
}
