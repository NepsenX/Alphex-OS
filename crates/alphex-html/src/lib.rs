//! `alphex-html` — dependency-free HTML tokenizer and simple DOM tree builder
//! for the Blood Browser rendering-engine foundation.
//!
//! The parser is intentionally small, bounded, and lenient, following the
//! error-recovery spirit of HTML while failing closed on resource limits:
//!
//! - Never panics on arbitrary input (including truncated or malformed tags).
//! - Enforces caller-supplied input size, nesting depth, node count, attribute
//!   length, and text length limits with explicit [`HtmlError`] errors.
//! - Uses an explicit open-element stack and iterative helpers, so tree depth
//!   is bounded by [`HtmlLimits::max_depth`] and never by call-stack recursion.
//! - Builds a forgiving tree: unmatched end tags are ignored, unclosed
//!   elements are auto-closed at EOF, and mismatched end tags close any
//!   intervening open elements.
//!
//! Supported syntax:
//! - Start/end tags, self-closing tags (`<br/>`, `<span/>`), and void elements
//!   (`area`, `base`, `br`, `col`, `embed`, `hr`, `img`, `input`, `link`,
//!   `meta`, `param`, `source`, `track`, `wbr`).
//! - Attributes: double-quoted, single-quoted, unquoted, boolean, whitespace
//!   around `=`. Names are ASCII-lowercased. Duplicate attributes keep the
//!   first occurrence (matching HTML). Values are entity-decoded.
//! - Comments (`<!-- ... -->`), declarations (`<!DOCTYPE ...>` and other
//!   `<!...>` bogus declarations), and processing instructions (`<?...?>`)
//!   are skipped.
//! - Raw text inside `<script>` and `<style>` up to the matching closing tag
//!   (case-insensitive, boundary-checked); no nested tags and no entity
//!   decoding inside raw text.
//! - Named entities `&amp; &lt; &gt; &quot; &apos;` and numeric decimal/hex
//!   character references (`&#65;`, `&#x41;`), each requiring a terminating
//!   `;`. Unknown entities and references without `;` are left literal.
//!   Numeric references that are syntactically valid but denote an invalid
//!   codepoint (NUL, surrogate, > U+10FFFF, or overflowing) decode to
//!   U+FFFD REPLACEMENT CHARACTER.
//! - A `<` that does not begin a valid tag/comment/declaration/PI is treated
//!   as literal text.
//!
//! Deliberate simplifications (not a full HTML5 tree builder):
//! - Incomplete tags at EOF (for example `<div class="x` or `<div`) are
//!   dropped, matching browser tokenizer EOF behavior.
//! - There is no implicit tag insertion or auto-closing (e.g. `<p>a<p>b`
//!   produces nested `p` elements). Only explicit end tags, raw-text closing
//!   tags, and EOF close elements.
//! - Raw-text elements are limited to `script` and `style`; `textarea`,
//!   `title`, etc. are parsed as normal elements.
//! - Comments split adjacent text runs into separate text nodes.
//! - Attribute values and text are decoded with the small fixed entity set
//!   above; the full HTML5 named entity table is not included.
//! - All size limits are measured in UTF-8 bytes.
//! - Callers that raise `max_depth` to very large values should be aware that
//!   the derived `Drop` of [`Node`] is recursive, so dropping an extremely
//!   deep tree may exceed stack space. Keep `max_depth` modest.

#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::fmt;

/// Resource limits enforced by [`parse_html`].
///
/// Limits fail closed: exceeding any of them returns an [`HtmlError`] rather
/// than silently truncating or allocating unbounded memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HtmlLimits {
    /// Maximum accepted input length in bytes (default: 1 MiB).
    pub max_input_bytes: usize,
    /// Maximum element nesting depth; root elements have depth 1
    /// (default: 64).
    pub max_depth: usize,
    /// Maximum total number of nodes, counting elements and text nodes
    /// (default: 4096).
    pub max_nodes: usize,
    /// Maximum length in bytes of an attribute name (raw) or decoded
    /// attribute value (default: 4 KiB).
    pub max_attr_len: usize,
    /// Maximum length in bytes of a single text node after entity decoding
    /// (default: 256 KiB).
    pub max_text_len: usize,
}

impl Default for HtmlLimits {
    fn default() -> Self {
        Self {
            max_input_bytes: 1024 * 1024,
            max_depth: 64,
            max_nodes: 4096,
            max_attr_len: 4 * 1024,
            max_text_len: 256 * 1024,
        }
    }
}

/// Errors returned by [`parse_html`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HtmlError {
    /// Input exceeded [`HtmlLimits::max_input_bytes`].
    InputTooLarge,
    /// Element nesting exceeded [`HtmlLimits::max_depth`].
    TooDeep,
    /// Total element + text node count exceeded [`HtmlLimits::max_nodes`].
    TooManyNodes,
    /// An attribute name or decoded value exceeded
    /// [`HtmlLimits::max_attr_len`].
    AttributeTooLong,
    /// A text node (including raw script/style text) exceeded
    /// [`HtmlLimits::max_text_len`].
    TextTooLong,
}

impl fmt::Display for HtmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            HtmlError::InputTooLarge => "HTML input exceeds configured byte limit",
            HtmlError::TooDeep => "HTML element nesting exceeds configured depth limit",
            HtmlError::TooManyNodes => "HTML node count exceeds configured limit",
            HtmlError::AttributeTooLong => "HTML attribute exceeds configured length limit",
            HtmlError::TextTooLong => "HTML text node exceeds configured length limit",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for HtmlError {}

/// A DOM attribute with an ASCII-lowercased name and entity-decoded value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    /// Lowercased attribute name.
    pub name: String,
    /// Entity-decoded attribute value (`""` for boolean attributes).
    pub value: String,
}

/// A minimal DOM node produced by [`parse_html`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    /// An element with a lowercased tag name, attributes, and children.
    Element {
        /// Lowercased tag name.
        tag: String,
        /// Attributes in source order (duplicates after the first dropped).
        attrs: Vec<Attribute>,
        /// Child nodes in document order.
        children: Vec<Node>,
    },
    /// A decoded text node.
    Text(String),
}

impl Node {
    /// Convenience accessor: the tag name if this node is an element.
    pub fn tag(&self) -> Option<&str> {
        match self {
            Node::Element { tag, .. } => Some(tag),
            Node::Text(_) => None,
        }
    }
}

/// Element tags treated as void (never have children, never push a frame).
const VOID_ELEMENTS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

fn is_void_element(tag: &str) -> bool {
    VOID_ELEMENTS.contains(&tag)
}

fn is_html_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0C)
}

fn is_tag_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':')
}

fn push_checked(
    out: &mut String,
    ch: char,
    max_len: usize,
    too_long: HtmlError,
) -> Result<(), HtmlError> {
    if out.len() + ch.len_utf8() > max_len {
        return Err(too_long);
    }
    out.push(ch);
    Ok(())
}

/// Parse a single entity reference at the start of `s` (which must begin with
/// `&`). Returns `(decoded_char, bytes_consumed)` or `None` if `s` does not
/// start with a recognized, semicolon-terminated entity.
///
/// Numeric references that are syntactically valid but map to an invalid
/// codepoint yield U+FFFD and consume the whole reference.
fn parse_entity(s: &str) -> Option<(char, usize)> {
    let bytes = s.as_bytes();
    if bytes.first() != Some(&b'&') {
        return None;
    }
    // Bound the scan window so "&" followed by lots of text stays linear.
    let max_scan = bytes.len().min(32);
    let semi = bytes[1..max_scan].iter().position(|&b| b == b';')? + 1;
    let content = &s[1..semi];
    let consumed = semi + 1;

    if let Some(rest) = content.strip_prefix('#') {
        let (digits, radix) = if let Some(hex) = rest.strip_prefix('x').or_else(|| rest.strip_prefix('X')) {
            (hex, 16u32)
        } else {
            (rest, 10u32)
        };
        if digits.is_empty() || !digits.bytes().all(|b| (b as char).is_digit(radix)) {
            return None;
        }
        let ch = match u32::from_str_radix(digits, radix) {
            Ok(0) | Err(_) => '\u{FFFD}',
            Ok(value) => char::from_u32(value).unwrap_or('\u{FFFD}'),
        };
        return Some((ch, consumed));
    }

    let ch = match content {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        _ => return None,
    };
    Some((ch, consumed))
}

/// Append `raw` to `out`, decoding the supported entity set and enforcing
/// `max_len` on the resulting UTF-8 byte length.
fn decode_into(
    raw: &str,
    out: &mut String,
    max_len: usize,
    too_long: HtmlError,
) -> Result<(), HtmlError> {
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if bytes[i] == b'&' {
            if let Some((ch, consumed)) = parse_entity(&raw[i..]) {
                push_checked(out, ch, max_len, too_long)?;
                i += consumed;
                continue;
            }
        }
        // `i` always lands on a UTF-8 char boundary: either the start, after
        // a full char advance, or after an ASCII entity reference.
        let ch = raw[i..].chars().next().unwrap_or('\u{FFFD}');
        push_checked(out, ch, max_len, too_long)?;
        i += ch.len_utf8();
    }
    Ok(())
}

fn decode_entities_limited(raw: &str, max_len: usize) -> Result<String, HtmlError> {
    let mut out = String::new();
    decode_into(raw, &mut out, max_len, HtmlError::AttributeTooLong)?;
    Ok(out)
}

struct Frame {
    tag: String,
    attrs: Vec<Attribute>,
    children: Vec<Node>,
}

struct Parser<'a> {
    input: &'a str,
    pos: usize,
    limits: &'a HtmlLimits,
    stack: Vec<Frame>,
    roots: Vec<Node>,
    nodes: usize,
}

impl<'a> Parser<'a> {
    fn account_node(&mut self) -> Result<(), HtmlError> {
        if self.nodes >= self.limits.max_nodes {
            return Err(HtmlError::TooManyNodes);
        }
        self.nodes += 1;
        Ok(())
    }

    fn append(&mut self, node: Node) {
        if let Some(top) = self.stack.last_mut() {
            top.children.push(node);
        } else {
            self.roots.push(node);
        }
    }

    fn flush_text(&mut self, text: &mut String) -> Result<(), HtmlError> {
        if text.is_empty() {
            return Ok(());
        }
        self.account_node()?;
        let node = Node::Text(std::mem::take(text));
        self.append(node);
        Ok(())
    }

    fn close_top(&mut self) {
        if let Some(frame) = self.stack.pop() {
            let node = Node::Element {
                tag: frame.tag,
                attrs: frame.attrs,
                children: frame.children,
            };
            self.append(node);
        }
    }

    fn skip_to_after(&mut self, needle: &str, from: usize) {
        if let Some(rel) = self.input[from..].find(needle) {
            self.pos = from + rel + needle.len();
        } else {
            self.pos = self.input.len();
        }
    }

    fn skip_to_gt(&mut self, from: usize) {
        if let Some(rel) = self.input[from..].find('>') {
            self.pos = from + rel + 1;
        } else {
            self.pos = self.input.len();
        }
    }

    fn run(&mut self) -> Result<(), HtmlError> {
        let mut text = String::new();
        while self.pos < self.input.len() {
            if self.input.as_bytes()[self.pos] != b'<' {
                let start = self.pos;
                let rel = self.input[start..]
                    .find('<')
                    .unwrap_or(self.input.len() - start);
                let end = start + rel;
                decode_into(
                    &self.input[start..end],
                    &mut text,
                    self.limits.max_text_len,
                    HtmlError::TextTooLong,
                )?;
                self.pos = end;
                continue;
            }

            // Current byte is `<`.
            let len = self.input.len();
            let next = if self.pos + 1 < len {
                Some(self.input.as_bytes()[self.pos + 1])
            } else {
                None
            };

            match next {
                Some(b'!') => {
                    let is_comment = self.input[self.pos..].starts_with("<!--");
                    let is_doctype = self.pos + 9 <= len
                        && self.input.as_bytes()[self.pos + 1..self.pos + 9]
                            .eq_ignore_ascii_case(b"!doctype");
                    self.flush_text(&mut text)?;
                    if is_comment {
                        self.skip_to_after("-->", self.pos + 4);
                    } else if is_doctype {
                        self.skip_to_gt(self.pos + 9);
                    } else {
                        // Bogus declaration / comment: skip to next `>`.
                        self.skip_to_gt(self.pos + 2);
                    }
                }
                Some(b'?') => {
                    self.flush_text(&mut text)?;
                    self.skip_to_after("?>", self.pos + 2);
                }
                Some(b'/')
                    if self.pos + 2 < len
                        && self.input.as_bytes()[self.pos + 2].is_ascii_alphabetic() =>
                {
                    self.flush_text(&mut text)?;
                    self.parse_end_tag();
                }
                Some(c) if c.is_ascii_alphabetic() => {
                    self.flush_text(&mut text)?;
                    self.parse_start_tag()?;
                }
                _ => {
                    // Malformed `<` (lone `<`, `<3`, `<>`, `</>`, `</ ` ...)
                    // is literal text.
                    push_checked(
                        &mut text,
                        '<',
                        self.limits.max_text_len,
                        HtmlError::TextTooLong,
                    )?;
                    self.pos += 1;
                }
            }
        }

        self.flush_text(&mut text)?;
        while !self.stack.is_empty() {
            self.close_top();
        }
        Ok(())
    }

    fn parse_end_tag(&mut self) {
        let bytes = self.input.as_bytes();
        let len = bytes.len();
        let mut i = self.pos + 2;
        let name_start = i;
        while i < len && is_tag_name_byte(bytes[i]) {
            i += 1;
        }
        let name = self.input[name_start..i].to_ascii_lowercase();
        // Skip any trailing attributes/whitespace until `>` (or EOF).
        while i < len && bytes[i] != b'>' {
            i += 1;
        }
        if i < len {
            i += 1;
        }
        self.pos = i;

        if let Some(idx) = self.stack.iter().rposition(|f| f.tag == name) {
            while self.stack.len() > idx {
                self.close_top();
            }
        }
        // Unmatched end tags are ignored.
    }

    fn parse_start_tag(&mut self) -> Result<(), HtmlError> {
        let bytes = self.input.as_bytes();
        let len = bytes.len();
        let mut i = self.pos + 1;

        // Tag name.
        let name_start = i;
        while i < len && is_tag_name_byte(bytes[i]) {
            i += 1;
        }
        let tag = self.input[name_start..i].to_ascii_lowercase();

        // Attributes.
        let mut attrs: Vec<Attribute> = Vec::new();
        let mut seen_attrs: HashSet<String> = HashSet::new();
        let mut self_closing = false;
        loop {
            while i < len && is_html_ws(bytes[i]) {
                i += 1;
            }
            if i >= len {
                // Incomplete start tag at EOF: drop it (browser-like).
                self.pos = len;
                return Ok(());
            }
            let b = bytes[i];
            if b == b'>' {
                i += 1;
                break;
            }
            if b == b'/' {
                if i + 1 < len && bytes[i + 1] == b'>' {
                    self_closing = true;
                    i += 2;
                    break;
                }
                // Stray slash acts as a separator.
                i += 1;
                continue;
            }

            // Attribute name.
            let attr_start = i;
            while i < len {
                let c = bytes[i];
                if is_html_ws(c) || c == b'=' || c == b'>' || c == b'/' {
                    break;
                }
                i += 1;
            }
            let raw_name = &self.input[attr_start..i];
            if raw_name.is_empty() {
                // Stray `=` with no name: consume to make progress.
                i += 1;
                continue;
            }
            if raw_name.len() > self.limits.max_attr_len {
                return Err(HtmlError::AttributeTooLong);
            }
            let name = raw_name.to_ascii_lowercase();

            // Optional `= value`.
            let mut j = i;
            while j < len && is_html_ws(bytes[j]) {
                j += 1;
            }
            let mut value = String::new();
            if j < len && bytes[j] == b'=' {
                j += 1;
                while j < len && is_html_ws(bytes[j]) {
                    j += 1;
                }
                if j >= len {
                    self.pos = len;
                    return Ok(());
                }
                let q = bytes[j];
                if q == b'"' || q == b'\'' {
                    j += 1;
                    let raw_start = j;
                    while j < len && bytes[j] != q {
                        j += 1;
                    }
                    if j >= len {
                        // Unterminated quoted value: drop the tag.
                        self.pos = len;
                        return Ok(());
                    }
                    let raw = &self.input[raw_start..j];
                    value = decode_entities_limited(raw, self.limits.max_attr_len)?;
                    j += 1; // closing quote
                    i = j;
                } else if q == b'>' {
                    // Missing value immediately before `>`: empty value.
                    i = j;
                } else {
                    let raw_start = j;
                    while j < len {
                        let c = bytes[j];
                        if is_html_ws(c) || c == b'>' {
                            break;
                        }
                        if c == b'/' && j + 1 < len && bytes[j + 1] == b'>' {
                            break;
                        }
                        j += 1;
                    }
                    let raw = &self.input[raw_start..j];
                    value = decode_entities_limited(raw, self.limits.max_attr_len)?;
                    i = j;
                }
            } else {
                i = j;
            }

            if seen_attrs.insert(name.clone()) {
                attrs.push(Attribute { name, value });
            }
        }

        self.pos = i;

        if self_closing || is_void_element(&tag) {
            self.account_node()?;
            self.append(Node::Element {
                tag,
                attrs,
                children: Vec::new(),
            });
            return Ok(());
        }

        if self.stack.len() + 1 > self.limits.max_depth {
            return Err(HtmlError::TooDeep);
        }
        self.account_node()?;
        self.stack.push(Frame {
            tag: tag.clone(),
            attrs,
            children: Vec::new(),
        });

        if tag == "script" || tag == "style" {
            let raw = self.consume_raw_text(&tag)?;
            if !raw.is_empty() {
                self.account_node()?;
                if let Some(top) = self.stack.last_mut() {
                    top.children.push(Node::Text(raw));
                }
            }
            self.close_top();
        }
        Ok(())
    }

    /// Consume raw text until the matching `</tag` closing tag (followed by
    /// whitespace, `/`, `>`, or EOF), advancing past its `>`. Returns the raw
    /// text without entity decoding, enforcing `max_text_len`.
    fn consume_raw_text(&mut self, tag: &str) -> Result<String, HtmlError> {
        let len = self.input.len();
        let start = self.pos;
        let tag_bytes = tag.as_bytes();
        let mut i = start;
        let mut found: Option<(usize, usize)> = None;

        while i + 2 + tag_bytes.len() <= len {
            let bytes = self.input.as_bytes();
            if bytes[i] == b'<' && bytes[i + 1] == b'/' {
                let name_start = i + 2;
                let name_end = name_start + tag_bytes.len();
                if bytes[name_start..name_end].eq_ignore_ascii_case(tag_bytes) {
                    let boundary = name_end == len
                        || is_html_ws(bytes[name_end])
                        || matches!(bytes[name_end], b'>' | b'/');
                    if boundary {
                        let mut j = name_end;
                        while j < len && self.input.as_bytes()[j] != b'>' {
                            j += 1;
                        }
                        if j < len {
                            j += 1;
                        }
                        found = Some((i, j));
                        break;
                    }
                }
            }
            i += 1;
        }

        let (text_end, next_pos) = match found {
            Some((text_end, next_pos)) => (text_end, next_pos),
            None => (len, len),
        };
        if text_end - start > self.limits.max_text_len {
            self.pos = next_pos;
            return Err(HtmlError::TextTooLong);
        }
        let raw = self.input[start..text_end].to_string();
        self.pos = next_pos;
        Ok(raw)
    }
}

/// Parse an HTML fragment into a list of root nodes.
///
/// The returned nodes follow document order. Root-level text is preserved as
/// [`Node::Text`] nodes. No wrapping `<html>`/`<body>` elements are invented.
///
/// # Errors
/// Returns the first [`HtmlError`] encountered when a limit in `limits` is
/// exceeded. Structural HTML problems (malformed tags, unmatched end tags,
/// unclosed elements) are recovered leniently, never as errors.
pub fn parse_html(input: &str, limits: &HtmlLimits) -> Result<Vec<Node>, HtmlError> {
    if input.len() > limits.max_input_bytes {
        return Err(HtmlError::InputTooLarge);
    }
    let mut parser = Parser {
        input,
        pos: 0,
        limits,
        stack: Vec::new(),
        roots: Vec::new(),
        nodes: 0,
    };
    parser.run()?;
    Ok(parser.roots)
}

/// Count all nodes in a subtree, including `node` itself, all descendant
/// elements, and all text nodes. Iterative, so arbitrarily deep trees cannot
/// overflow the call stack.
pub fn node_count(node: &Node) -> usize {
    let mut count = 0usize;
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        count += 1;
        if let Node::Element { children, .. } = current {
            for child in children {
                stack.push(child);
            }
        }
    }
    count
}

/// Concatenate all descendant text nodes in document order. Iterative.
pub fn text_content(node: &Node) -> String {
    let mut out = String::new();
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        match current {
            Node::Text(text) => out.push_str(text),
            Node::Element { children, .. } => {
                for child in children.iter().rev() {
                    stack.push(child);
                }
            }
        }
    }
    out
}

/// Find the first element in `node`'s subtree (including `node` itself) whose
/// tag matches `tag` case-insensitively. Iterative depth-first pre-order.
pub fn find_by_tag<'a>(node: &'a Node, tag: &str) -> Option<&'a Node> {
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        if let Node::Element {
            tag: current_tag,
            children,
            ..
        } = current
        {
            if current_tag.eq_ignore_ascii_case(tag) {
                return Some(current);
            }
            for child in children.iter().rev() {
                stack.push(child);
            }
        }
    }
    None
}

/// Escape text for safe inclusion in HTML text or a double/single-quoted
/// attribute. Escapes `&`, `<`, `>`, `"` and `'` (as `&#39;`) so the result
/// round-trips through [`parse_html`] without injecting markup.
pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> Vec<Node> {
        parse_html(input, &HtmlLimits::default()).expect("parse should succeed")
    }

    fn element(node: &Node) -> (&str, &[Attribute], &[Node]) {
        match node {
            Node::Element {
                tag,
                attrs,
                children,
            } => (tag, attrs, children),
            Node::Text(text) => panic!("expected element, got text {text:?}"),
        }
    }

    fn text_of(node: &Node) -> &str {
        match node {
            Node::Text(text) => text,
            Node::Element { tag, .. } => panic!("expected text, got element <{tag}>"),
        }
    }

    fn attr<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
        let (_, attrs, _) = element(node);
        attrs
            .iter()
            .find(|a| a.name == name)
            .map(|a| a.value.as_str())
    }

    #[test]
    fn default_limits_are_sensible() {
        let limits = HtmlLimits::default();
        assert_eq!(limits.max_input_bytes, 1024 * 1024);
        assert_eq!(limits.max_depth, 64);
        assert_eq!(limits.max_nodes, 4096);
        assert_eq!(limits.max_attr_len, 4096);
        assert_eq!(limits.max_text_len, 256 * 1024);
    }

    #[test]
    fn simple_document() {
        let nodes = parse("<html><body><p>Hello</p></body></html>");
        assert_eq!(nodes.len(), 1);
        let (tag, attrs, children) = element(&nodes[0]);
        assert_eq!(tag, "html");
        assert!(attrs.is_empty());
        assert_eq!(children.len(), 1);
        let (body_tag, _, body_children) = element(&children[0]);
        assert_eq!(body_tag, "body");
        let (p_tag, _, p_children) = element(&body_children[0]);
        assert_eq!(p_tag, "p");
        assert_eq!(text_of(&p_children[0]), "Hello");
    }

    #[test]
    fn empty_input_and_text_only_document() {
        assert!(parse("").is_empty());
        let nodes = parse("hello world");
        assert_eq!(nodes.len(), 1);
        assert_eq!(text_of(&nodes[0]), "hello world");
    }

    #[test]
    fn nested_elements_and_text_order() {
        let nodes = parse("<div><span>a</span>b<em>c</em></div>");
        assert_eq!(nodes.len(), 1);
        let (tag, _, children) = element(&nodes[0]);
        assert_eq!(tag, "div");
        assert_eq!(children.len(), 3);
        assert_eq!(element(&children[0]).0, "span");
        assert_eq!(text_of(&children[1]), "b");
        assert_eq!(element(&children[2]).0, "em");
        assert_eq!(text_of(&element(&children[2]).2[0]), "c");
        assert_eq!(text_content(&nodes[0]), "abc");
    }

    #[test]
    fn attribute_forms_double_single_unquoted_boolean() {
        let nodes = parse(
            r#"<input type="text" name='user' value=abc disabled data-flag>"#,
        );
        let node = &nodes[0];
        assert_eq!(attr(node, "type"), Some("text"));
        assert_eq!(attr(node, "name"), Some("user"));
        assert_eq!(attr(node, "value"), Some("abc"));
        assert_eq!(attr(node, "disabled"), Some(""));
        assert_eq!(attr(node, "data-flag"), Some(""));
        assert_eq!(element(node).1.len(), 5);
    }

    #[test]
    fn attribute_names_lowercased_values_preserved() {
        let nodes = parse("<DIV CLASS=\"Foo Bar\" ID='Main'>x</DIV>");
        let (tag, attrs, _) = element(&nodes[0]);
        assert_eq!(tag, "div");
        assert_eq!(attrs[0].name, "class");
        assert_eq!(attrs[0].value, "Foo Bar");
        assert_eq!(attrs[1].name, "id");
        assert_eq!(attrs[1].value, "Main");
    }

    #[test]
    fn duplicate_attributes_keep_first() {
        let nodes = parse("<p id=\"a\" id=\"b\" class=\"c\">x</p>");
        let (_, attrs, _) = element(&nodes[0]);
        assert_eq!(attrs.len(), 2);
        assert_eq!(attrs[0].name, "id");
        assert_eq!(attrs[0].value, "a");
        assert_eq!(attrs[1].name, "class");
        assert_eq!(attrs[1].value, "c");
    }

    #[test]
    fn many_attributes_parse_without_quadratic_blowup() {
        // Duplicate detection must not compare each new attribute against all
        // previous ones; otherwise a tag with many attributes is O(n^2).
        let count = 20_000;
        let mut html = String::from("<div");
        for i in 0..count {
            html.push_str(&format!(" a{i}=\"v{i}\""));
        }
        html.push_str(" a0=\"duplicate\" a1=\"duplicate\">x</div>");
        let nodes = parse(&html);
        let (tag, attrs, children) = element(&nodes[0]);
        assert_eq!(tag, "div");
        assert_eq!(attrs.len(), count);
        assert_eq!(attrs[0].name, "a0");
        assert_eq!(attrs[0].value, "v0");
        assert_eq!(attrs[count - 1].name, format!("a{}", count - 1));
        assert_eq!(attrs[count - 1].value, format!("v{}", count - 1));
        assert_eq!(text_of(&children[0]), "x");
    }

    #[test]
    fn whitespace_around_attributes_and_newlines() {
        let nodes = parse("<div\n class = \"a\" \t id = 'b' >x</div >");
        let (tag, attrs, children) = element(&nodes[0]);
        assert_eq!(tag, "div");
        assert_eq!(attrs.len(), 2);
        assert_eq!(attrs[0].name, "class");
        assert_eq!(attrs[0].value, "a");
        assert_eq!(attrs[1].name, "id");
        assert_eq!(attrs[1].value, "b");
        assert_eq!(text_of(&children[0]), "x");
    }

    #[test]
    fn unquoted_values_with_slashes_and_missing_value() {
        let nodes = parse("<a href=http://example.com/x>link</a><p data-x=>y</p><img src=x/>");
        assert_eq!(element(&nodes[0]).1[0].value, "http://example.com/x");
        assert_eq!(text_content(&nodes[0]), "link");
        let (_, attrs, children) = element(&nodes[1]);
        assert_eq!(attrs[0].name, "data-x");
        assert_eq!(attrs[0].value, "");
        assert_eq!(text_of(&children[0]), "y");
        let img = &nodes[2];
        assert_eq!(element(img).0, "img");
        assert_eq!(attr(img, "src"), Some("x"));
        assert!(element(img).2.is_empty());
    }

    #[test]
    fn self_closing_tags() {
        let nodes = parse("<div/><span />text<circle r=\"1\"/>");
        assert_eq!(nodes.len(), 4);
        assert_eq!(element(&nodes[0]).0, "div");
        assert!(element(&nodes[0]).2.is_empty());
        assert_eq!(element(&nodes[1]).0, "span");
        assert!(element(&nodes[1]).2.is_empty());
        assert_eq!(text_of(&nodes[2]), "text");
        let (tag, _, children) = element(&nodes[3]);
        assert_eq!(tag, "circle");
        assert!(children.is_empty());
        assert_eq!(attr(&nodes[3], "r"), Some("1"));
    }

    #[test]
    fn all_void_elements_have_no_children() {
        for tag in [
            "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param",
            "source", "track", "wbr",
        ] {
            let html = format!("<{tag}>");
            let nodes = parse(&html);
            assert_eq!(nodes.len(), 1, "tag {tag}");
            assert_eq!(element(&nodes[0]).0, tag);
            assert!(element(&nodes[0]).2.is_empty(), "tag {tag}");
            let html_closed = format!("<{tag}>inside</{tag}>");
            let nodes = parse(&html_closed);
            assert_eq!(nodes.len(), 2, "tag {tag}");
            assert_eq!(text_of(&nodes[1]), "inside");
        }
    }

    #[test]
    fn void_elements_inside_elements_do_not_close_parent() {
        let nodes = parse("<p>a<br>b<hr><img src=x>c</p>");
        let (_, _, children) = element(&nodes[0]);
        assert_eq!(children.len(), 6);
        assert_eq!(text_of(&children[0]), "a");
        assert_eq!(element(&children[1]).0, "br");
        assert_eq!(text_of(&children[2]), "b");
        assert_eq!(element(&children[3]).0, "hr");
        assert_eq!(element(&children[4]).0, "img");
        assert_eq!(text_of(&children[5]), "c");
    }

    #[test]
    fn comments_doctype_pi_and_bogus_declarations_skipped() {
        let nodes = parse(
            "<!DOCTYPE html><?xml version=\"1.0\"?><!-- hidden <b>x</b> --><html><body>a<!-- c -->b</body></html>",
        );
        assert_eq!(nodes.len(), 1);
        let (tag, _, children) = element(&nodes[0]);
        assert_eq!(tag, "html");
        let (body_tag, _, body_children) = element(&children[0]);
        assert_eq!(body_tag, "body");
        assert_eq!(body_children.len(), 2);
        assert_eq!(text_of(&body_children[0]), "a");
        assert_eq!(text_of(&body_children[1]), "b");

        let nodes = parse("a<!-- never ends");
        assert_eq!(text_content(&nodes[0]), "a");

        let nodes = parse("<!doctype html><p>x</p>");
        assert_eq!(element(&nodes[0]).0, "p");

        let nodes = parse("<?pi unterminated");
        assert!(nodes.is_empty());

        let nodes = parse("<!foo bar><p>x</p>");
        assert_eq!(nodes.len(), 1);
        assert_eq!(element(&nodes[0]).0, "p");
    }

    #[test]
    fn script_raw_text_skips_tags_and_entities() {
        let src = "if (a < b) { x = \"</div>\"; y = \"&amp;\"; }";
        let html = format!("<script>{src}</script>");
        let nodes = parse(&html);
        assert_eq!(nodes.len(), 1);
        let (tag, _, children) = element(&nodes[0]);
        assert_eq!(tag, "script");
        assert_eq!(children.len(), 1);
        assert_eq!(text_of(&children[0]), src);
        assert_eq!(node_count(&nodes[0]), 2);
    }

    #[test]
    fn style_raw_text_and_closing_tag_boundaries() {
        let css = "a > b { color: red; }";
        let nodes = parse(&format!("<style>{css}</style>"));
        assert_eq!(element(&nodes[0]).0, "style");
        assert_eq!(text_content(&nodes[0]), css);

        let nodes = parse("<script>x</scriptx></script>");
        assert_eq!(text_content(&nodes[0]), "x</scriptx>");

        let nodes = parse("<SCRIPT>x</sCrIpT >");
        assert_eq!(element(&nodes[0]).0, "script");
        assert_eq!(text_content(&nodes[0]), "x");
    }

    #[test]
    fn script_attributes_and_unterminated_script() {
        let nodes = parse("<script type=\"text/javascript\" defer>let x = 1;</script>");
        let (tag, attrs, _) = element(&nodes[0]);
        assert_eq!(tag, "script");
        assert_eq!(attrs.len(), 2);
        assert_eq!(attrs[0].name, "type");
        assert_eq!(attrs[0].value, "text/javascript");
        assert_eq!(attrs[1].name, "defer");
        assert_eq!(attrs[1].value, "");
        assert_eq!(text_content(&nodes[0]), "let x = 1;");

        let nodes = parse("<script>abc");
        assert_eq!(element(&nodes[0]).0, "script");
        assert_eq!(text_content(&nodes[0]), "abc");
    }

    #[test]
    fn named_entities_decoded() {
        let nodes = parse("<p>&amp;&lt;&gt;&quot;&#39;&apos;</p>");
        assert_eq!(text_content(&nodes[0]), "&<>\"''");
    }

    #[test]
    fn numeric_entities_decimal_and_hex() {
        let nodes = parse("<p>&#65;&#x42;&#X43;&#x1F600;</p>");
        assert_eq!(text_content(&nodes[0]), "ABC\u{1F600}");
    }

    #[test]
    fn invalid_numeric_entities_become_replacement_char() {
        // Invalid syntax stays literal.
        let nodes = parse("<p>&#xZZ; &#; &#x;</p>");
        assert_eq!(text_content(&nodes[0]), "&#xZZ; &#; &#x;");
        // Syntactically valid but invalid codepoints map to U+FFFD.
        let nodes = parse("<p>&#xD800;&#1114112;&#0;&#99999999999999999999;</p>");
        assert_eq!(
            text_content(&nodes[0]),
            "\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}"
        );
    }

    #[test]
    fn unknown_named_and_semicolonless_entities_left_literal() {
        let nodes = parse("<p>&nbsp; &foo; &amp &lt</p>");
        assert_eq!(text_content(&nodes[0]), "&nbsp; &foo; &amp &lt");
    }

    #[test]
    fn entities_decoded_in_attributes() {
        let nodes = parse(
            "<a title=\"Tom &amp; &quot;Jerry&quot; &#x41;\" data-q='&#39;' href=/x?a=1&amp;b=2>hi</a>",
        );
        let node = &nodes[0];
        assert_eq!(attr(node, "title"), Some("Tom & \"Jerry\" A"));
        assert_eq!(attr(node, "data-q"), Some("'"));
        assert_eq!(attr(node, "href"), Some("/x?a=1&b=2"));
    }

    #[test]
    fn malformed_lt_treated_as_text() {
        let nodes = parse("<p>1 < 2 and 3 > 2</p>");
        assert_eq!(text_content(&nodes[0]), "1 < 2 and 3 > 2");

        let nodes = parse("<p>a <> b <3 c </> d</p>");
        assert_eq!(text_content(&nodes[0]), "a <> b <3 c </> d");

        let nodes = parse("x <");
        assert_eq!(text_content(&nodes[0]), "x <");

        let nodes = parse("a <<b>c</b>");
        assert_eq!(nodes.len(), 2);
        assert_eq!(text_of(&nodes[0]), "a <");
        assert_eq!(element(&nodes[1]).0, "b");
        assert_eq!(text_content(&nodes[1]), "c");
    }

    #[test]
    fn unclosed_tags_autoclosed_at_eof() {
        let nodes = parse("<div><p>hello");
        assert_eq!(nodes.len(), 1);
        let (tag, _, children) = element(&nodes[0]);
        assert_eq!(tag, "div");
        let (p_tag, _, p_children) = element(&children[0]);
        assert_eq!(p_tag, "p");
        assert_eq!(text_of(&p_children[0]), "hello");
        assert_eq!(node_count(&nodes[0]), 3);
    }

    #[test]
    fn unmatched_end_tags_ignored() {
        let nodes = parse("</div></p><p>a</p></span></br>");
        assert_eq!(nodes.len(), 1);
        assert_eq!(element(&nodes[0]).0, "p");
        assert_eq!(text_content(&nodes[0]), "a");
    }

    #[test]
    fn mismatched_end_tag_closes_intervening_elements() {
        let nodes = parse("<div><span>x</div>y");
        assert_eq!(nodes.len(), 2);
        let (tag, _, children) = element(&nodes[0]);
        assert_eq!(tag, "div");
        assert_eq!(children.len(), 1);
        let (span_tag, _, span_children) = element(&children[0]);
        assert_eq!(span_tag, "span");
        assert_eq!(text_of(&span_children[0]), "x");
        assert_eq!(text_of(&nodes[1]), "y");
    }

    #[test]
    fn end_tag_with_trailing_junk_ignored() {
        let nodes = parse("<div>x</div class=\"y\" id=z>w");
        assert_eq!(nodes.len(), 2);
        assert_eq!(element(&nodes[0]).0, "div");
        assert_eq!(text_content(&nodes[0]), "x");
        assert_eq!(text_of(&nodes[1]), "w");
    }

    #[test]
    fn incomplete_start_tag_at_eof_dropped() {
        let nodes = parse("<p>a</p><div class=\"oops");
        assert_eq!(nodes.len(), 1);
        assert_eq!(element(&nodes[0]).0, "p");
        assert_eq!(text_content(&nodes[0]), "a");

        let nodes = parse("<p>a</p><div");
        assert_eq!(nodes.len(), 1);
        assert_eq!(element(&nodes[0]).0, "p");

        assert!(parse("<div class=").is_empty());
        assert!(parse("<div a='x").is_empty());
        assert!(parse("<div a=x").is_empty());
    }

    #[test]
    fn unicode_content_and_attributes_preserved() {
        let nodes = parse("<p title=\"héllo 😀\" data-日本語=\"値\">日本語 — café 😀</p>");
        let node = &nodes[0];
        assert_eq!(element(node).0, "p");
        assert_eq!(attr(node, "title"), Some("héllo 😀"));
        assert_eq!(attr(node, "data-日本語"), Some("値"));
        assert_eq!(text_content(node), "日本語 — café 😀");
    }

    #[test]
    fn truncated_input_never_panics() {
        let sample = "<!DOCTYPE html><html lang=\"en\"><!-- c --><body><div class='a' id=x data-b=\"Tom &amp; Jerry\"><p>Hello <b>world</b> &lt;3 &#x1F600; &bogus;</p><script>if (a < b) x = \"</div>\";</script><style>p{color:red}</style><br/><img src=x></div></body></html>";
        let limits = HtmlLimits::default();
        for (idx, _) in sample.char_indices().chain(std::iter::once((sample.len(), ' '))) {
            let result = parse_html(&sample[..idx], &limits);
            assert!(result.is_ok(), "prefix ending at {idx} failed: {result:?}");
        }
        for tiny in [
            "<", "</", "</>", "<!", "<!--", "<!-", "<?", "<a", "<a ", "<a b", "<a b=", "<a b='",
            "<a b=\"x", "<a b=c", "&#", "&#x", "&#;", "&", "<script", "<script>", "<script>x",
            "<style>x</style", "<br", "</div", "<div><span></div>", "<<<<", ">>>>", "<a a=<b>",
            "</", "</ ", "<//>", "<!---->", "<!-->", "<?>", "<a/", "<a//",
        ] {
            let result = parse_html(tiny, &limits);
            assert!(result.is_ok(), "input {tiny:?} failed: {result:?}");
        }
    }

    #[test]
    fn limit_input_too_large() {
        let limits = HtmlLimits {
            max_input_bytes: 5,
            ..HtmlLimits::default()
        };
        assert!(parse_html("abcde", &limits).is_ok());
        assert_eq!(
            parse_html("abcdef", &limits),
            Err(HtmlError::InputTooLarge)
        );
        // Limit counts bytes, not chars (😀 = 4 bytes + "xy" = 2 bytes).
        assert_eq!(
            parse_html("😀xy", &limits),
            Err(HtmlError::InputTooLarge)
        );
    }

    #[test]
    fn limit_too_deep() {
        let limits = HtmlLimits {
            max_depth: 3,
            ..HtmlLimits::default()
        };
        assert!(parse_html("<a><b><c></c></b></a>", &limits).is_ok());
        assert_eq!(
            parse_html("<a><b><c><d></d></c></b></a>", &limits),
            Err(HtmlError::TooDeep)
        );
        assert_eq!(parse_html("<a><b><c><d>", &limits), Err(HtmlError::TooDeep));
        // Self-closing and void elements do not add nesting depth.
        assert!(parse_html("<br><img/><p>x</p>", &HtmlLimits { max_depth: 1, ..HtmlLimits::default() }).is_ok());
        // Raw-text elements are still depth-checked when pushed.
        assert_eq!(
            parse_html("<a><b><c><script>x</script></c></b></a>", &limits),
            Err(HtmlError::TooDeep)
        );
    }

    #[test]
    fn limit_too_many_nodes() {
        let limits = HtmlLimits {
            max_nodes: 2,
            ..HtmlLimits::default()
        };
        assert!(parse_html("<i></i><i></i>", &limits).is_ok());
        assert_eq!(
            parse_html("<i></i><i></i><i></i>", &limits),
            Err(HtmlError::TooManyNodes)
        );
        // Text nodes count too: p + text = 2 nodes fits, p + b + text = 3 does not.
        assert!(parse_html("<p>x</p>", &limits).is_ok());
        assert_eq!(
            parse_html("<p><b>x</b></p>", &limits),
            Err(HtmlError::TooManyNodes)
        );
        assert!(parse_html("<p>x", &HtmlLimits { max_nodes: 2, ..HtmlLimits::default() }).is_ok());
        // Raw script text counts as a node.
        assert_eq!(
            parse_html("<script>x</script>", &HtmlLimits { max_nodes: 1, ..HtmlLimits::default() }),
            Err(HtmlError::TooManyNodes)
        );
    }

    #[test]
    fn limit_attribute_too_long() {
        let limits = HtmlLimits {
            max_attr_len: 5,
            ..HtmlLimits::default()
        };
        assert!(parse_html("<p title=\"abcde\">", &limits).is_ok());
        assert_eq!(
            parse_html("<p title=\"abcdef\">", &limits),
            Err(HtmlError::AttributeTooLong)
        );
        assert_eq!(
            parse_html("<p abcdef=\"1\">", &limits),
            Err(HtmlError::AttributeTooLong)
        );
        assert_eq!(
            parse_html("<p abcdef>", &limits),
            Err(HtmlError::AttributeTooLong)
        );
        // Limit is applied to decoded value bytes: raw entities may be longer.
        assert!(parse_html("<p title=\"&amp;&amp;&amp;&amp;&amp;\">", &limits).is_ok());
        assert_eq!(
            parse_html("<p title=\"&amp;&amp;&amp;&amp;&amp;&amp;\">", &limits),
            Err(HtmlError::AttributeTooLong)
        );
    }

    #[test]
    fn limit_text_too_long() {
        let limits = HtmlLimits {
            max_text_len: 5,
            ..HtmlLimits::default()
        };
        assert!(parse_html("<p>abcde</p>", &limits).is_ok());
        assert_eq!(
            parse_html("<p>abcdef</p>", &limits),
            Err(HtmlError::TextTooLong)
        );
        // Multi-byte UTF-8 counts in bytes (emoji = 4 bytes).
        assert!(parse_html("<p>😀</p>", &limits).is_ok());
        assert_eq!(parse_html("<p>😀😀</p>", &limits), Err(HtmlError::TextTooLong));
        // Per text node, not cumulative across the document.
        assert!(parse_html("<p>abc</p><p>def</p>", &HtmlLimits { max_text_len: 3, ..HtmlLimits::default() }).is_ok());
        // Raw script/style text is bounded as well.
        assert_eq!(
            parse_html("<script>abcdef</script>", &limits),
            Err(HtmlError::TextTooLong)
        );
        assert_eq!(
            parse_html("<style>abcdef</style>", &limits),
            Err(HtmlError::TextTooLong)
        );
        // Decoded text is what counts.
        assert_eq!(
            parse_html("<p>&#x1F600;&#x1F600;</p>", &limits),
            Err(HtmlError::TextTooLong)
        );
    }

    #[test]
    fn escape_html_basic_and_roundtrip() {
        assert_eq!(escape_html(""), "");
        assert_eq!(
            escape_html("<a href=\"x\">Tom & 'Jerry'</a>"),
            "&lt;a href=&quot;x&quot;&gt;Tom &amp; &#39;Jerry&#39;&lt;/a&gt;"
        );
        for sample in [
            "plain text",
            "<b>bold</b> & \"quotes\" 'single'",
            "emoji 😀 & 日本語 — café",
            "a&amp;b",
            "<!-- not a comment -->",
            "line1\nline2\ttab",
        ] {
            let escaped = escape_html(sample);
            assert!(!escaped.contains('<'), "escaped output must not contain raw '<'");
            let nodes = parse(&format!("<p>{escaped}</p>"));
            assert_eq!(nodes.len(), 1);
            assert_eq!(text_content(&nodes[0]), sample);
        }
    }

    #[test]
    fn text_content_and_node_count_helpers() {
        let nodes = parse("<div>a<b>b</b>c<i>d<u>e</u></i></div>");
        assert_eq!(text_content(&nodes[0]), "abcde");
        // div, "a", b, "b", "c", i, "d", u, "e" = 9 nodes.
        assert_eq!(node_count(&nodes[0]), 9);
        assert_eq!(node_count(&Node::Text("hi".into())), 1);
        assert_eq!(text_content(&Node::Text("hi".into())), "hi");
        let nodes = parse("<br>");
        assert_eq!(node_count(&nodes[0]), 1);
    }

    #[test]
    fn find_by_tag_finds_first_match_case_insensitively() {
        let nodes = parse("<html><body><div><p>hi</p></div><p>second</p></body></html>");
        let html = &nodes[0];
        assert_eq!(find_by_tag(html, "html"), Some(html));
        assert_eq!(find_by_tag(html, "P"), Some(&element(&find_by_tag(html, "div").unwrap()).2[0]));
        let p = find_by_tag(html, "p").unwrap();
        assert_eq!(text_content(p), "hi");
        assert_eq!(find_by_tag(html, "span"), None);
        assert_eq!(find_by_tag(&Node::Text("x".into()), "p"), None);
    }

    #[test]
    fn error_display_messages() {
        assert_eq!(
            HtmlError::InputTooLarge.to_string(),
            "HTML input exceeds configured byte limit"
        );
        assert_eq!(
            HtmlError::TooDeep.to_string(),
            "HTML element nesting exceeds configured depth limit"
        );
        assert_eq!(
            HtmlError::TooManyNodes.to_string(),
            "HTML node count exceeds configured limit"
        );
        assert_eq!(
            HtmlError::AttributeTooLong.to_string(),
            "HTML attribute exceeds configured length limit"
        );
        assert_eq!(
            HtmlError::TextTooLong.to_string(),
            "HTML text node exceeds configured length limit"
        );
        let _: &dyn std::error::Error = &HtmlError::TooDeep;
    }

    #[test]
    fn node_tag_accessor() {
        let nodes = parse("<div>a</div>");
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].tag(), Some("div"));
        let children = &element(&nodes[0]).2;
        assert_eq!(children[0].tag(), None);
    }
}
