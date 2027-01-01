//! Resource limits applied while parsing untrusted stylesheets.

/// Limits that bound parsing work for untrusted input.
///
/// All limits are inclusive: a value exactly at the limit is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CssLimits {
    /// Maximum accepted input length in bytes. Larger input fails with
    /// [`CssError::InputTooLarge`](crate::CssError::InputTooLarge) before
    /// any parsing happens.
    pub max_input_bytes: usize,
    /// Maximum number of style rules. Exceeding it fails with
    /// [`CssError::TooManyRules`](crate::CssError::TooManyRules).
    pub max_rules: usize,
    /// Maximum number of declarations in a single rule. Exceeding it fails
    /// with [`CssError::TooManyDeclarations`](crate::CssError::TooManyDeclarations).
    pub max_declarations_per_rule: usize,
    /// Maximum stored value length in bytes, checked after trimming and
    /// `!important` removal. Longer values fail with
    /// [`CssError::InvalidDeclaration`](crate::CssError::InvalidDeclaration).
    pub max_value_len: usize,
}

impl Default for CssLimits {
    fn default() -> Self {
        Self {
            max_input_bytes: 1024 * 1024, // 1 MiB
            max_rules: 4096,
            max_declarations_per_rule: 256,
            max_value_len: 4096, // 4 KiB
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CssLimits;

    #[test]
    fn default_limits_match_the_specification() {
        let l = CssLimits::default();
        assert_eq!(l.max_input_bytes, 1024 * 1024);
        assert_eq!(l.max_rules, 4096);
        assert_eq!(l.max_declarations_per_rule, 256);
        assert_eq!(l.max_value_len, 4096);
    }
}
