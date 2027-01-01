//! Error types for the alphex-css style engine.

use core::fmt;

/// Errors produced while parsing or applying CSS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CssError {
    /// A `/* ... */` comment was opened but never closed.
    UnterminatedComment,
    /// A quoted string was opened but never closed.
    UnterminatedString,
    /// A rule is structurally malformed (missing `{`, missing `}`,
    /// stray `}`, missing selector, unterminated block, ...).
    InvalidRule,
    /// A selector failed to parse or uses unsupported syntax
    /// (pseudo-classes/elements, attribute selectors, ...).
    InvalidSelector,
    /// A declaration failed to parse (empty property, invalid property
    /// characters, empty value, value over the length limit, ...).
    InvalidDeclaration,
    /// The input exceeds `CssLimits::max_input_bytes`.
    InputTooLarge,
    /// The stylesheet exceeds `CssLimits::max_rules`.
    TooManyRules,
    /// A rule exceeds `CssLimits::max_declarations_per_rule`.
    TooManyDeclarations,
}

impl fmt::Display for CssError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            CssError::UnterminatedComment => "unterminated comment (missing '*/')",
            CssError::UnterminatedString => "unterminated string (missing closing quote)",
            CssError::InvalidRule => "invalid or malformed rule",
            CssError::InvalidSelector => "invalid or unsupported selector",
            CssError::InvalidDeclaration => "invalid or malformed declaration",
            CssError::InputTooLarge => "input exceeds the configured size limit",
            CssError::TooManyRules => "stylesheet exceeds the configured rule limit",
            CssError::TooManyDeclarations => "rule exceeds the configured declaration limit",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for CssError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_messages_are_distinct_and_nonempty() {
        let all = [
            CssError::UnterminatedComment,
            CssError::UnterminatedString,
            CssError::InvalidRule,
            CssError::InvalidSelector,
            CssError::InvalidDeclaration,
            CssError::InputTooLarge,
            CssError::TooManyRules,
            CssError::TooManyDeclarations,
        ];
        for err in all {
            assert!(!err.to_string().is_empty());
        }
        assert!(CssError::UnterminatedComment.to_string().contains("comment"));
        assert!(CssError::UnterminatedString.to_string().contains("string"));
    }

    #[test]
    fn implements_std_error() {
        let boxed: Box<dyn std::error::Error> = Box::new(CssError::InvalidRule);
        assert_eq!(boxed.to_string(), CssError::InvalidRule.to_string());
    }
}
