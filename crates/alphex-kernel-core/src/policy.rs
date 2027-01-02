//! Strict, allocation-free kernel-domain policy model.
//!
//! This module provides the host-tested policy model parsed by the M8 boot
//! kernel from [`BOOT_KERNEL_POLICY`] for Blood kernel-domain policy loading
//! and enforcement. Linux remains responsible for actual privileged
//! enforcement.
//!
//! # Declarative text format
//!
//! A policy is a UTF-8 text document. Blank lines and `#` comments (from `#`
//! to the end of the line) are ignored. Fields are separated by ASCII
//! whitespace; no whitespace is allowed inside a syscall list.
//!
//! ```text
//! # Example kernel policy
//! policy kernel-v1
//! task 1 allow 2,4,6,7,8,17,18
//! task 2 allow 2,6,7,8
//! max_user_pages 16
//! ```
//!
//! Directives:
//!
//! - `policy kernel-v1` must be the first directive and may appear once.
//! - `task <pid> allow <syscall>,<syscall>,...` declares one task rule. PIDs
//!   are non-zero `u32` values and must be unique. Each listed syscall must be
//!   in `1..=1024` (see [`MIN_SYSCALL`] and [`MAX_SYSCALL`]) and unique within
//!   the rule. A task may list at most [`MAX_SYSCALLS_PER_TASK`] syscalls and
//!   a policy may declare at most [`MAX_TASKS`] tasks.
//! - `max_user_pages <n>` is required exactly once. It sets the per-policy
//!   limit on user memory windows to `n * 4096` bytes (`n` in
//!   `1..=USER_MAX_PAGES`, where the user range is
//!   `0x1000..=0x0000_8000_0000_0000`).
//!
//! # Semantics
//!
//! Authorization is default-deny: unknown PIDs, syscalls not listed for a known
//! PID, and invalid user windows are denied. There is no implicit allow-all
//! rule and no heap allocation; all storage is fixed-size inside
//! [`KernelPolicy`].
//!
//! # Resource caps
//!
//! Parsing rejects sources larger than [`MAX_SOURCE_BYTES`] (1 MiB), documents
//! with more than [`MAX_LINES`] lines (blank/comment lines included), and raw
//! lines longer than [`MAX_LINE_BYTES`] bytes (including `\r` and comments).
//! Rejected inputs produce a [`PolicyError`] and never panic.

/// Maximum number of `task` rules in one policy.
pub const MAX_TASKS: usize = 8;
/// Maximum number of allowed syscalls per task rule.
pub const MAX_SYSCALLS_PER_TASK: usize = 32;
/// Lowest accepted syscall number.
pub const MIN_SYSCALL: u64 = 1;
/// Highest accepted syscall number (inclusive).
pub const MAX_SYSCALL: u64 = 1024;
/// User page size in bytes.
pub const PAGE_SIZE: u64 = 4096;
/// Lowest valid byte address of a user window (one page above null).
pub const USER_MIN: u64 = 0x1000;
/// Upper exclusive bound of the user address range.
pub const USER_MAX: u64 = 0x0000_8000_0000_0000;
/// Maximum number of user pages representable in the user address range.
pub const USER_MAX_PAGES: u64 = (USER_MAX - USER_MIN) / PAGE_SIZE;
/// Maximum accepted policy source length in bytes.
pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;
/// Maximum accepted number of newline-separated lines.
pub const MAX_LINES: usize = 64;
/// Maximum accepted raw line length in bytes.
pub const MAX_LINE_BYTES: usize = 256;

/// Boot policy parsed by the M8 kernel during boot.
///
/// Allows PID 1 syscalls `2,6,7,8,17,18`, allows PIDs 2 and 3 syscalls
/// `1..=9`, and configures a 512-page user-window limit.
pub const BOOT_KERNEL_POLICY: &str = "\
policy kernel-v1
task 1 allow 2,6,7,8,17,18
task 2 allow 1,2,3,4,5,6,7,8,9,10,11,12,13,14
task 3 allow 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16
max_user_pages 512
";

/// Errors produced while parsing a kernel policy document.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PolicyError {
    /// The document contains no directives.
    Empty,
    /// The source exceeds [`MAX_SOURCE_BYTES`].
    SourceTooLong,
    /// The document contains more than [`MAX_LINES`] lines.
    TooManyLines,
    /// A raw line exceeds [`MAX_LINE_BYTES`] bytes.
    LineTooLong,
    /// The `policy kernel-v1` header is missing or appears too late.
    MissingHeader,
    /// The `policy` header appears more than once.
    DuplicateHeader,
    /// The `policy` version token is not `kernel-v1`.
    UnsupportedVersion,
    /// A directive keyword is not recognized.
    UnknownDirective,
    /// A numeric token is empty, non-decimal, or overflows `u64`.
    InvalidNumber,
    /// More than [`MAX_TASKS`] task rules were declared.
    TooManyTasks,
    /// A task rule lists more than [`MAX_SYSCALLS_PER_TASK`] syscalls.
    TooManyRules,
    /// Two task rules use the same PID.
    DuplicateTask,
    /// A `task` rule has no allow list after `allow`.
    MissingAllowList,
    /// A syscall number is repeated inside one task rule.
    DuplicateSyscall,
    /// The required `max_user_pages` directive is missing.
    MissingMaxPages,
    /// The `max_user_pages` directive appears more than once.
    DuplicateMaxPages,
    /// A number is syntactically valid but outside its permitted range.
    OutOfRange,
    /// A directive has the wrong shape or an unexpected token.
    BadSyntax,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct TaskRule {
    pid: u32,
    syscall_count: u8,
    syscalls: [u16; MAX_SYSCALLS_PER_TASK],
}

impl TaskRule {
    const EMPTY: Self = Self {
        pid: 0,
        syscall_count: 0,
        syscalls: [0; MAX_SYSCALLS_PER_TASK],
    };

    fn contains_syscall(&self, syscall: u16) -> bool {
        let mut index = 0;
        while index < self.syscall_count as usize {
            if self.syscalls[index] == syscall {
                return true;
            }
            index += 1;
        }
        false
    }
}

/// Parsed, bounded kernel policy with default-deny authorization.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KernelPolicy {
    rules: [TaskRule; MAX_TASKS],
    task_count: u8,
    max_user_pages: u64,
}

impl KernelPolicy {
    /// Parses a policy document in the module-documented text format.
    ///
    /// The parser is strict: unknown directives, malformed numbers, duplicate
    /// tasks/syscalls, missing or duplicate limits, and cap violations are all
    /// rejected with a [`PolicyError`].
    pub fn parse(source: &str) -> Result<Self, PolicyError> {
        if source.len() > MAX_SOURCE_BYTES {
            return Err(PolicyError::SourceTooLong);
        }

        let mut policy = Self {
            rules: [TaskRule::EMPTY; MAX_TASKS],
            task_count: 0,
            max_user_pages: 0,
        };
        let mut seen_header = false;
        let mut seen_max_pages = false;
        let mut saw_content = false;
        let mut line_count = 0usize;

        let body = source.strip_suffix('\n').unwrap_or(source);
        for raw_line in body.split('\n') {
            line_count += 1;
            if line_count > MAX_LINES {
                return Err(PolicyError::TooManyLines);
            }
            let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            if line.len() > MAX_LINE_BYTES {
                return Err(PolicyError::LineTooLong);
            }
            let code = match line.find('#') {
                Some(index) => &line[..index],
                None => line,
            };
            let mut tokens = code.split_whitespace();
            let Some(first) = tokens.next() else {
                continue;
            };
            saw_content = true;

            match first {
                "policy" => {
                    if seen_header {
                        return Err(PolicyError::DuplicateHeader);
                    }
                    let Some(version) = tokens.next() else {
                        return Err(PolicyError::BadSyntax);
                    };
                    if tokens.next().is_some() {
                        return Err(PolicyError::BadSyntax);
                    }
                    if version != "kernel-v1" {
                        return Err(PolicyError::UnsupportedVersion);
                    }
                    seen_header = true;
                }
                "task" => {
                    if !seen_header {
                        return Err(PolicyError::MissingHeader);
                    }
                    let Some(pid_token) = tokens.next() else {
                        return Err(PolicyError::BadSyntax);
                    };
                    let pid_value = parse_u64_decimal(pid_token)?;
                    if pid_value == 0 || pid_value > u64::from(u32::MAX) {
                        return Err(PolicyError::OutOfRange);
                    }
                    let pid = pid_value as u32;

                    let Some(keyword) = tokens.next() else {
                        return Err(PolicyError::BadSyntax);
                    };
                    if keyword != "allow" {
                        return Err(PolicyError::BadSyntax);
                    }
                    let Some(list) = tokens.next() else {
                        return Err(PolicyError::MissingAllowList);
                    };
                    if tokens.next().is_some() {
                        return Err(PolicyError::BadSyntax);
                    }
                    if policy.find_task(pid).is_some() {
                        return Err(PolicyError::DuplicateTask);
                    }
                    if policy.task_count as usize >= MAX_TASKS {
                        return Err(PolicyError::TooManyTasks);
                    }

                    let mut rule = TaskRule {
                        pid,
                        ..TaskRule::EMPTY
                    };
                    for part in list.split(',') {
                        if part.is_empty() {
                            return Err(PolicyError::BadSyntax);
                        }
                        let value = parse_u64_decimal(part)?;
                        if !(MIN_SYSCALL..=MAX_SYSCALL).contains(&value) {
                            return Err(PolicyError::OutOfRange);
                        }
                        let syscall = value as u16;
                        if rule.contains_syscall(syscall) {
                            return Err(PolicyError::DuplicateSyscall);
                        }
                        if rule.syscall_count as usize >= MAX_SYSCALLS_PER_TASK {
                            return Err(PolicyError::TooManyRules);
                        }
                        rule.syscalls[rule.syscall_count as usize] = syscall;
                        rule.syscall_count += 1;
                    }
                    policy.rules[policy.task_count as usize] = rule;
                    policy.task_count += 1;
                }
                "max_user_pages" => {
                    if !seen_header {
                        return Err(PolicyError::MissingHeader);
                    }
                    if seen_max_pages {
                        return Err(PolicyError::DuplicateMaxPages);
                    }
                    let Some(value_token) = tokens.next() else {
                        return Err(PolicyError::BadSyntax);
                    };
                    let value = parse_u64_decimal(value_token)?;
                    if tokens.next().is_some() {
                        return Err(PolicyError::BadSyntax);
                    }
                    if value == 0 || value > USER_MAX_PAGES {
                        return Err(PolicyError::OutOfRange);
                    }
                    policy.max_user_pages = value;
                    seen_max_pages = true;
                }
                _ => return Err(PolicyError::UnknownDirective),
            }
        }

        if !saw_content {
            return Err(PolicyError::Empty);
        }
        if !seen_header {
            return Err(PolicyError::MissingHeader);
        }
        if !seen_max_pages {
            return Err(PolicyError::MissingMaxPages);
        }
        Ok(policy)
    }

    /// Returns the number of declared task rules.
    pub const fn task_count(&self) -> usize {
        self.task_count as usize
    }

    /// Returns the total number of allowed syscall entries across all tasks.
    pub const fn rule_count(&self) -> usize {
        let mut total = 0usize;
        let mut index = 0usize;
        while index < self.task_count as usize {
            total += self.rules[index].syscall_count as usize;
            index += 1;
        }
        total
    }

    /// Returns the configured user-window page limit.
    pub const fn max_user_pages(&self) -> u64 {
        self.max_user_pages
    }

    /// Authorizes `syscall` for `pid`.
    ///
    /// Default-deny: unknown PIDs, out-of-range syscalls, and syscalls absent
    /// from the PID's allow list return `false`.
    pub fn authorize_syscall(&self, pid: u32, syscall: u64) -> bool {
        if !(MIN_SYSCALL..=MAX_SYSCALL).contains(&syscall) {
            return false;
        }
        let syscall = syscall as u16;
        let mut index = 0usize;
        while index < self.task_count as usize {
            let rule = &self.rules[index];
            if rule.pid == pid {
                return rule.contains_syscall(syscall);
            }
            index += 1;
        }
        false
    }

    /// Authorizes a user memory window `[start, start + len)`.
    ///
    /// The window must be non-empty, page-aligned in both `start` and `len`,
    /// lie within `USER_MIN..USER_MAX`, not overflow, and not exceed
    /// `max_user_pages * 4096` bytes.
    pub fn authorize_user_window(&self, start: u64, len: u64) -> bool {
        if len == 0 {
            return false;
        }
        if start % PAGE_SIZE != 0 || len % PAGE_SIZE != 0 {
            return false;
        }
        if start < USER_MIN {
            return false;
        }
        let Some(end) = start.checked_add(len) else {
            return false;
        };
        if end > USER_MAX {
            return false;
        }
        let Some(limit) = self.max_user_pages.checked_mul(PAGE_SIZE) else {
            return false;
        };
        len <= limit
    }

    fn find_task(&self, pid: u32) -> Option<usize> {
        let mut index = 0usize;
        while index < self.task_count as usize {
            if self.rules[index].pid == pid {
                return Some(index);
            }
            index += 1;
        }
        None
    }
}

fn parse_u64_decimal(text: &str) -> Result<u64, PolicyError> {
    if text.is_empty() {
        return Err(PolicyError::InvalidNumber);
    }
    let mut value = 0u64;
    for byte in text.bytes() {
        if !byte.is_ascii_digit() {
            return Err(PolicyError::InvalidNumber);
        }
        let digit = u64::from(byte - b'0');
        value = value
            .checked_mul(10)
            .and_then(|current| current.checked_add(digit))
            .ok_or(PolicyError::InvalidNumber)?;
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::string::ToString;

    const SAMPLE: &str = "\
# kernel policy sample
policy kernel-v1
task 1 allow 2,4,6,7,8,17,18
task 2 allow 2,6,7,8
max_user_pages 16
";

    fn minimal(extra: &str) -> std::string::String {
        let mut text = std::string::String::from("policy kernel-v1\n");
        text.push_str(extra);
        text.push_str("\nmax_user_pages 16\n");
        text
    }

    #[test]
    fn valid_policy_parses_and_reports_counts() {
        let policy = KernelPolicy::parse(SAMPLE).expect("valid policy");
        assert_eq!(policy.task_count(), 2);
        assert_eq!(policy.rule_count(), 11);
        assert_eq!(policy.max_user_pages(), 16);
    }

    #[test]
    fn authorize_syscall_allows_listed_and_denies_by_default() {
        let policy = KernelPolicy::parse(SAMPLE).expect("valid policy");
        assert!(policy.authorize_syscall(1, 2));
        assert!(policy.authorize_syscall(1, 4));
        assert!(policy.authorize_syscall(1, 18));
        assert!(!policy.authorize_syscall(1, 3));
        assert!(!policy.authorize_syscall(1, 9));
        assert!(policy.authorize_syscall(2, 6));
        assert!(policy.authorize_syscall(2, 8));
        assert!(!policy.authorize_syscall(2, 4));
        assert!(!policy.authorize_syscall(2, 17));
        assert!(!policy.authorize_syscall(0, 2));
        assert!(!policy.authorize_syscall(3, 2));
        assert!(!policy.authorize_syscall(u32::MAX, 6));
        assert!(!policy.authorize_syscall(1, 0));
        assert!(!policy.authorize_syscall(1, MAX_SYSCALL + 1));
        assert!(!policy.authorize_syscall(1, u64::MAX));
    }

    #[test]
    fn syscall_boundaries_one_and_cap_are_accepted() {
        let policy = KernelPolicy::parse(&minimal("task 7 allow 1,1024")).expect("valid");
        assert!(policy.authorize_syscall(7, 1));
        assert!(policy.authorize_syscall(7, 1024));
        assert!(!policy.authorize_syscall(7, 0));
        assert!(!policy.authorize_syscall(7, 1025));
        assert!(!policy.authorize_syscall(7, 2048));
        assert_eq!(
            KernelPolicy::parse(&minimal("task 7 allow 0")),
            Err(PolicyError::OutOfRange)
        );
        assert_eq!(
            KernelPolicy::parse(&minimal("task 7 allow 1025")),
            Err(PolicyError::OutOfRange)
        );
    }

    #[test]
    fn duplicate_task_is_rejected() {
        assert_eq!(
            KernelPolicy::parse(&minimal("task 1 allow 2\ntask 1 allow 3")),
            Err(PolicyError::DuplicateTask)
        );
        assert_eq!(
            KernelPolicy::parse(&minimal("task 1 allow 2\ntask 1 allow 2")),
            Err(PolicyError::DuplicateTask)
        );
    }

    #[test]
    fn duplicate_syscall_within_rule_is_rejected() {
        assert_eq!(
            KernelPolicy::parse(&minimal("task 1 allow 2,3,2")),
            Err(PolicyError::DuplicateSyscall)
        );
        assert_eq!(
            KernelPolicy::parse(&minimal("task 1 allow 1024,1024")),
            Err(PolicyError::DuplicateSyscall)
        );
    }

    #[test]
    fn malformed_and_overflowing_numbers_are_rejected() {
        for token in ["abc", "1x", "+2", "-2", "0x10", "2.0", "99999999999999999999999999", "18446744073709551616"] {
            assert_eq!(
                KernelPolicy::parse(&minimal(&std::format!("task 1 allow {token}"))),
                Err(PolicyError::InvalidNumber),
                "token {token}"
            );
        }
        for pid in ["abc", "18446744073709551616", "+1", "-1"] {
            assert_eq!(
                KernelPolicy::parse(&minimal(&std::format!("task {pid} allow 2"))),
                Err(PolicyError::InvalidNumber),
                "pid {pid}"
            );
        }
        assert_eq!(
            KernelPolicy::parse(&minimal("max_user_pages nope")),
            Err(PolicyError::InvalidNumber)
        );
        assert_eq!(
            KernelPolicy::parse(&minimal("max_user_pages 99999999999999999999999")),
            Err(PolicyError::InvalidNumber)
        );
    }

    #[test]
    fn pid_and_page_ranges_are_enforced() {
        assert_eq!(
            KernelPolicy::parse(&minimal("task 0 allow 2")),
            Err(PolicyError::OutOfRange)
        );
        assert_eq!(
            KernelPolicy::parse(&minimal("task 4294967296 allow 2")),
            Err(PolicyError::OutOfRange)
        );
        let max_pid = KernelPolicy::parse(&minimal("task 4294967295 allow 2")).expect("max pid");
        assert!(max_pid.authorize_syscall(u32::MAX, 2));

        assert_eq!(
            KernelPolicy::parse("policy kernel-v1\nmax_user_pages 0\n"),
            Err(PolicyError::OutOfRange)
        );
        assert_eq!(
            KernelPolicy::parse(&std::format!("policy kernel-v1\nmax_user_pages {}\n", USER_MAX_PAGES + 1)),
            Err(PolicyError::OutOfRange)
        );
        let max_pages = KernelPolicy::parse(&std::format!(
            "policy kernel-v1\nmax_user_pages {USER_MAX_PAGES}\n"
        ))
        .expect("max pages accepted");
        assert_eq!(max_pages.max_user_pages(), USER_MAX_PAGES);
        assert_eq!(max_pages.task_count(), 0);
        assert_eq!(max_pages.rule_count(), 0);
        assert!(!max_pages.authorize_syscall(1, 1));
    }

    #[test]
    fn unknown_directive_is_rejected() {
        assert_eq!(
            KernelPolicy::parse("policy kernel-v1\nfoobar 1\nmax_user_pages 16\n"),
            Err(PolicyError::UnknownDirective)
        );
        assert_eq!(
            KernelPolicy::parse("policy kernel-v1\nallow_all\nmax_user_pages 16\n"),
            Err(PolicyError::UnknownDirective)
        );
        assert_eq!(
            KernelPolicy::parse("task 1 allow 2\npolicy kernel-v1\nmax_user_pages 16\n"),
            Err(PolicyError::MissingHeader)
        );
        assert_eq!(
            KernelPolicy::parse("max_user_pages 16\npolicy kernel-v1\n"),
            Err(PolicyError::MissingHeader)
        );
    }

    #[test]
    fn header_must_be_exactly_once_and_supported() {
        assert_eq!(
            KernelPolicy::parse("max_user_pages 16\n"),
            Err(PolicyError::MissingHeader)
        );
        assert_eq!(
            KernelPolicy::parse("policy kernel-v2\nmax_user_pages 16\n"),
            Err(PolicyError::UnsupportedVersion)
        );
        assert_eq!(
            KernelPolicy::parse("policy\nmax_user_pages 16\n"),
            Err(PolicyError::BadSyntax)
        );
        assert_eq!(
            KernelPolicy::parse("policy kernel-v1 extra\nmax_user_pages 16\n"),
            Err(PolicyError::BadSyntax)
        );
        assert_eq!(
            KernelPolicy::parse("policy kernel-v1\npolicy kernel-v1\nmax_user_pages 16\n"),
            Err(PolicyError::DuplicateHeader)
        );
        assert_eq!(
            KernelPolicy::parse("policy kernel-v1\n"),
            Err(PolicyError::MissingMaxPages)
        );
    }

    #[test]
    fn comments_whitespace_crlf_and_tabs_are_tolerated() {
        let source = "\
   # leading comment\r
\t \r
  policy\tkernel-v1   # header comment\r
\t task   1   allow  2, 4, 6 # not allowed? actually space in list is separate token\r
";
        // Whitespace inside the list is rejected; clean spacing is accepted.
        assert_eq!(KernelPolicy::parse(source), Err(PolicyError::BadSyntax));

        let source = "\
   # leading comment\r
\t \r
  policy\tkernel-v1   # header comment\r
\t task   1   allow  2,4,6   # allowed list comment\r
task 2 allow 8\r
   max_user_pages   4   # page limit\r
# trailing comment\r
";
        let policy = KernelPolicy::parse(source).expect("valid with comments");
        assert_eq!(policy.task_count(), 2);
        assert_eq!(policy.rule_count(), 4);
        assert_eq!(policy.max_user_pages(), 4);
        assert!(policy.authorize_syscall(1, 6));
        assert!(policy.authorize_syscall(2, 8));
        assert!(!policy.authorize_syscall(2, 6));
    }

    #[test]
    fn missing_duplicate_and_bad_max_pages_are_rejected() {
        assert_eq!(
            KernelPolicy::parse("policy kernel-v1\ntask 1 allow 2\n"),
            Err(PolicyError::MissingMaxPages)
        );
        assert_eq!(
            KernelPolicy::parse("policy kernel-v1\nmax_user_pages 16\nmax_user_pages 32\n"),
            Err(PolicyError::DuplicateMaxPages)
        );
        assert_eq!(
            KernelPolicy::parse("policy kernel-v1\nmax_user_pages 16\nmax_user_pages 16\n"),
            Err(PolicyError::DuplicateMaxPages)
        );
        assert_eq!(
            KernelPolicy::parse("policy kernel-v1\nmax_user_pages\n"),
            Err(PolicyError::BadSyntax)
        );
        assert_eq!(
            KernelPolicy::parse("policy kernel-v1\nmax_user_pages 16 32\n"),
            Err(PolicyError::BadSyntax)
        );
    }

    #[test]
    fn task_limit_is_enforced() {
        let mut source = std::string::String::from("policy kernel-v1\n");
        for pid in 1..=MAX_TASKS {
            source.push_str(&std::format!("task {pid} allow {pid}\n"));
        }
        source.push_str("max_user_pages 16\n");
        let policy = KernelPolicy::parse(&source).expect("max tasks accepted");
        assert_eq!(policy.task_count(), MAX_TASKS);
        assert_eq!(policy.rule_count(), MAX_TASKS);

        source.insert_str(
            source.find("max_user_pages").expect("limit line"),
            "task 9 allow 9\n",
        );
        assert_eq!(
            KernelPolicy::parse(&source),
            Err(PolicyError::TooManyTasks)
        );
    }

    #[test]
    fn rule_limit_is_enforced() {
        let max_list: std::vec::Vec<std::string::String> =
            (1..=MAX_SYSCALLS_PER_TASK).map(|n| n.to_string()).collect();
        let policy = KernelPolicy::parse(&minimal(&std::format!(
            "task 1 allow {}",
            max_list.join(",")
        )))
        .expect("max rules accepted");
        assert_eq!(policy.rule_count(), MAX_SYSCALLS_PER_TASK);
        assert!(policy.authorize_syscall(1, 32));

        let mut over_list = max_list;
        over_list.push("33".to_string());
        assert_eq!(
            KernelPolicy::parse(&minimal(&std::format!(
                "task 1 allow {}",
                over_list.join(",")
            ))),
            Err(PolicyError::TooManyRules)
        );
    }

    #[test]
    fn allow_list_and_syntax_errors_are_rejected() {
        assert_eq!(
            KernelPolicy::parse(&minimal("task 1 allow")),
            Err(PolicyError::MissingAllowList)
        );
        assert_eq!(
            KernelPolicy::parse(&minimal("task 1 allow 2,")),
            Err(PolicyError::BadSyntax)
        );
        assert_eq!(
            KernelPolicy::parse(&minimal("task 1 allow ,2")),
            Err(PolicyError::BadSyntax)
        );
        assert_eq!(
            KernelPolicy::parse(&minimal("task 1 allow 2,,4")),
            Err(PolicyError::BadSyntax)
        );
        assert_eq!(
            KernelPolicy::parse(&minimal("task 1 allow 2 4")),
            Err(PolicyError::BadSyntax)
        );
        assert_eq!(
            KernelPolicy::parse(&minimal("task 1 forbid 2")),
            Err(PolicyError::BadSyntax)
        );
        assert_eq!(
            KernelPolicy::parse(&minimal("task")),
            Err(PolicyError::BadSyntax)
        );
        assert_eq!(
            KernelPolicy::parse(&minimal("task 1")),
            Err(PolicyError::BadSyntax)
        );
        assert_eq!(
            KernelPolicy::parse(&minimal("task 1 allow 2 extra")),
            Err(PolicyError::BadSyntax)
        );
    }

    #[test]
    fn user_window_checks_alignment_range_overflow_and_limit() {
        let policy = KernelPolicy::parse(&minimal("task 1 allow 2")).expect("valid");
        // max_user_pages = 16 -> 65536 bytes.
        assert!(policy.authorize_user_window(0x1000, 0x1000));
        assert!(policy.authorize_user_window(0x2000, 65536));
        assert!(policy.authorize_user_window(0x1000, 65536));
        assert!(!policy.authorize_user_window(0x1000, 65536 + PAGE_SIZE));
        assert!(!policy.authorize_user_window(0x1000, 0));
        assert!(!policy.authorize_user_window(0, 0x1000));
        assert!(!policy.authorize_user_window(0, 0));
        assert!(!policy.authorize_user_window(0x1800, 0x1000));
        assert!(!policy.authorize_user_window(0x1000, 0x800));
        assert!(!policy.authorize_user_window(0x1000, 0x1001));
        assert!(!policy.authorize_user_window(u64::MAX - 0xFFF, 0x2000));
        assert!(!policy.authorize_user_window(u64::MAX, PAGE_SIZE));
        assert!(!policy.authorize_user_window(USER_MAX, PAGE_SIZE));

        let max_pages = KernelPolicy::parse(&std::format!(
            "policy kernel-v1\nmax_user_pages {USER_MAX_PAGES}\n"
        ))
        .expect("max pages");
        assert!(max_pages.authorize_user_window(USER_MIN, PAGE_SIZE));
        assert!(max_pages.authorize_user_window(USER_MAX - PAGE_SIZE, PAGE_SIZE));
        assert!(max_pages.authorize_user_window(USER_MIN, USER_MAX - USER_MIN));
        assert!(!max_pages.authorize_user_window(USER_MAX - PAGE_SIZE, PAGE_SIZE * 2));
        assert!(!max_pages.authorize_user_window(USER_MAX - PAGE_SIZE + 1, PAGE_SIZE));
    }

    #[test]
    fn empty_inputs_are_rejected() {
        assert_eq!(KernelPolicy::parse(""), Err(PolicyError::Empty));
        assert_eq!(KernelPolicy::parse("   \n\t\r\n"), Err(PolicyError::Empty));
        assert_eq!(
            KernelPolicy::parse("# only a comment\n# another\n"),
            Err(PolicyError::Empty)
        );
    }

    #[test]
    fn resource_caps_are_enforced() {
        let long_line = std::format!("policy kernel-v1 {}#\n", " ".repeat(MAX_LINE_BYTES));
        assert_eq!(
            KernelPolicy::parse(&long_line),
            Err(PolicyError::LineTooLong)
        );

        let mut many_lines = std::string::String::new();
        for _ in 0..=MAX_LINES {
            many_lines.push_str("# line\n");
        }
        assert_eq!(
            KernelPolicy::parse(&many_lines),
            Err(PolicyError::TooManyLines)
        );

        let mut many_blank = std::string::String::new();
        for _ in 0..MAX_LINES {
            many_blank.push_str("#\n");
        }
        assert_eq!(KernelPolicy::parse(&many_blank), Err(PolicyError::Empty));

        let mut huge = std::string::String::from("policy kernel-v1\n");
        huge.push_str(&"#".repeat(MAX_SOURCE_BYTES));
        assert_eq!(
            KernelPolicy::parse(&huge),
            Err(PolicyError::SourceTooLong)
        );
    }

    #[test]
    fn policy_without_tasks_denies_everything() {
        let policy = KernelPolicy::parse("policy kernel-v1\nmax_user_pages 1\n").expect("valid");
        assert_eq!(policy.task_count(), 0);
        assert_eq!(policy.rule_count(), 0);
        assert_eq!(policy.max_user_pages(), 1);
        assert!(!policy.authorize_syscall(1, 1));
        assert!(!policy.authorize_syscall(0, 1));
        assert!(policy.authorize_user_window(0x1000, PAGE_SIZE));
        assert!(!policy.authorize_user_window(0x1000, PAGE_SIZE * 2));
    }

    #[test]
    fn boot_kernel_policy_parses_with_expected_counts() {
        let policy = KernelPolicy::parse(BOOT_KERNEL_POLICY).expect("boot policy parses");
        assert_eq!(policy.task_count(), 3);
        assert_eq!(policy.rule_count(), 36);
        assert_eq!(policy.max_user_pages(), 512);
    }

    #[test]
    fn boot_kernel_policy_authorizes_pid1() {
        let policy = KernelPolicy::parse(BOOT_KERNEL_POLICY).expect("boot policy parses");
        for syscall in [2, 6, 7, 8, 17, 18] {
            assert!(
                policy.authorize_syscall(1, syscall),
                "pid 1 should allow syscall {syscall}"
            );
        }
        for syscall in [1, 16, 99, 0] {
            assert!(
                !policy.authorize_syscall(1, syscall),
                "pid 1 should deny syscall {syscall}"
            );
        }
    }

    #[test]
    fn boot_kernel_policy_authorizes_pid2_and_pid3_range() {
        let policy = KernelPolicy::parse(BOOT_KERNEL_POLICY).expect("boot policy parses");
        // PID 2: read/write/open/close/stat/getpid/exit/yield/wait plus the
        // IPC and capability syscalls; mmap/munmap stay denied (its `munmap`
        // denial arms the timer preemption test).
        for syscall in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14] {
            assert!(
                policy.authorize_syscall(2, syscall),
                "pid 2 should allow syscall {syscall}"
            );
        }
        for syscall in [15, 16, 17, 18, 99] {
            assert!(
                !policy.authorize_syscall(2, syscall),
                "pid 2 should deny syscall {syscall}"
            );
        }
        // PID 3: everything PID 2 has plus mmap/munmap; clock/debug_log stay
        // denied (its `debug_log` call is the policy-denial test).
        for syscall in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16] {
            assert!(
                policy.authorize_syscall(3, syscall),
                "pid 3 should allow syscall {syscall}"
            );
        }
        for syscall in [17, 18, 99] {
            assert!(
                !policy.authorize_syscall(3, syscall),
                "pid 3 should deny syscall {syscall}"
            );
        }
    }

    #[test]
    fn boot_kernel_policy_denies_unknown_pid_and_out_of_range_syscall() {
        let policy = KernelPolicy::parse(BOOT_KERNEL_POLICY).expect("boot policy parses");
        assert!(!policy.authorize_syscall(4, 2));
        assert!(!policy.authorize_syscall(4, 1));
        assert!(!policy.authorize_syscall(1, 1025));
        assert!(!policy.authorize_syscall(2, 1025));
    }

    #[test]
    fn task_order_does_not_affect_authorization() {
        let policy = KernelPolicy::parse(
            "policy kernel-v1\ntask 9 allow 1\ntask 2 allow 2\nmax_user_pages 1\n",
        )
        .expect("valid");
        assert!(policy.authorize_syscall(9, 1));
        assert!(policy.authorize_syscall(2, 2));
        assert!(!policy.authorize_syscall(9, 2));
        assert!(!policy.authorize_syscall(2, 1));
    }
}
