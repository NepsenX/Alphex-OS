//! # alphex-js
//!
//! A standalone, dependency-free JavaScript interpreter for Blood Browser
//! pages and Alphex OS automation scripts. It implements a practical
//! ECMAScript-shaped subset with a hand-written lexer, recursive-descent
//! parser, and tree-walking interpreter:
//!
//! - Values: `undefined`, `null`, booleans, IEEE-754 numbers, UTF-8 strings,
//!   arrays, plain objects, functions, arrow functions, native functions, and
//!   error objects.
//! - Statements: `var`/`let`/`const`, blocks, `if`/`else`, `while`,
//!   `do...while`, three-part `for`, `break`, `continue`, `return`, `throw`,
//!   `try`/`catch`/`finally`, function declarations, and expression
//!   statements with newline-based semicolon insertion.
//! - Expressions: literals, identifiers, `this`, array and object literals
//!   (with shorthand properties), function/arrow expressions, calls,
//!   `new`, member access, unary/update/binary/logical/assignment/conditional
//!   and comma operators.
//! - Built-ins: `print`, `console.log/info/warn/error/debug`, `Math`,
//!   `Array` (`isArray` plus `push`, `pop`, `shift`, `unshift`, `join`,
//!   `slice`, `indexOf`, `includes`, `map`, `filter`, `forEach`, `reduce`,
//!   `some`, `every`, `reverse`, `concat`), `Object.keys`, `Object`,
//!   `Number`, `String`, `Boolean`, `parseInt`, `parseFloat`, `isNaN`,
//!   `isFinite`, `Error`, `TypeError`, `RangeError`, `ReferenceError`,
//!   `NaN`, and `Infinity`.
//! - String methods: `charAt`, `charCodeAt`, `slice`, `substring`,
//!   `indexOf`, `includes`, `startsWith`, `endsWith`, `toUpperCase`,
//!   `toLowerCase`, `trim`, `split`, `repeat`, `replace`, `toString`.
//! - DOM bridge: a global `document` object with `getElementById(id)` that
//!   returns an element handle backed by the [`Host`], `createElement(tag)`
//!   that creates a detached element handle (validated ASCII tag names,
//!   lowercased before reaching the host), and a `title` property
//!   (readable and writable through the host). Element handles expose
//!   `textContent`/`innerText` (readable and writable), `id` and `className`
//!   attribute properties, `getAttribute(name)`/`setAttribute(name, value)`,
//!   and `appendChild(child)`/`removeChild(child)` structural methods (both
//!   return the child element). Attribute names are ASCII-lowercased before
//!   reaching the host. Missing or unsupported host hooks fail closed: reads
//!   yield `null`/`""`, and rejected mutations surface as script errors.
//!
//! ## Resource limits
//!
//! Every evaluation runs under [`JsLimits`]: a source-size cap, a step limit
//! checked on every statement, loop iteration, expression node, and call, a
//! call-depth cap, a maximum string length, and a maximum array length.
//! Exceeding a limit returns a [`JsError`] instead of hanging or exhausting
//! memory. Parser nesting is additionally bounded to protect the host stack.
//!
//! ## Host integration
//!
//! `print(...)` and `console.*` forward formatted messages to a [`Host`]
//! implementation, letting the browser CLI, Blood policy tooling, or tests
//! capture output without touching global process state.
//!
//! ## Deliberate limitations
//!
//! The subset is intentionally smaller than full ECMAScript: there are no
//! regular expressions, template literals, classes, generators/async,
//! modules, `switch`, `for...in`/`for...of`, spread/rest parameters,
//! destructuring, getters/setters, or prototypes. The DOM bridge is likewise
//! minimal: `document.getElementById`, `document.createElement`,
//! `document.title`, element text, `id`/`className`,
//! `getAttribute`/`setAttribute`, and `appendChild`/`removeChild` exist; there
//! are no DOM events, timers, CSSOM/style objects, query selectors, text-node
//! creation, or `innerHTML`.
//! String indexing uses Unicode scalar values rather than UTF-16 code units,
//! and `let` bindings in `for` loops share one environment per loop.
//!
//! ## Example
//!
//! ```
//! let result = alphex_js::eval("const add = (a, b) => a + b; add(2, 3);").unwrap();
//! assert_eq!(result.as_number(), Some(5.0));
//! ```
//!
//! ```text
//! print("hello", 1 + 1); // host.log("hello 2")
//! ```

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod ast;
mod builtins;
mod interpreter;
mod lexer;
mod parser;
#[cfg(test)]
mod tests;
mod value;

use std::fmt;

pub use value::Value;

/// Resource limits for one JavaScript evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JsLimits {
    /// Maximum source code size in bytes (default 1 MiB).
    pub max_source_bytes: usize,
    /// Maximum executed interpreter steps (default 200,000).
    pub max_steps: u64,
    /// Maximum nested call depth (default 64).
    pub max_depth: usize,
    /// Maximum string length in bytes (default 4 MiB).
    pub max_string_bytes: usize,
    /// Maximum array length in elements (default 1,000,000).
    pub max_array_length: usize,
}

impl Default for JsLimits {
    fn default() -> Self {
        Self {
            max_source_bytes: 1024 * 1024,
            max_steps: 200_000,
            max_depth: 64,
            max_string_bytes: 4 * 1024 * 1024,
            max_array_length: 1_000_000,
        }
    }
}

/// Error returned by lexing, parsing, or evaluating JavaScript.
#[derive(Debug, Clone)]
pub enum JsError {
    /// Source text could not be tokenized or parsed.
    Syntax {
        /// 1-based line number of the error.
        line: usize,
        /// Human-readable description.
        message: String,
    },
    /// An identifier was read before being declared.
    Reference(String),
    /// A runtime type error (for example calling a non-function).
    Type(String),
    /// A numeric/range error (for example an invalid array length).
    Range(String),
    /// A value thrown with `throw`.
    Exception(Value),
    /// The execution step limit was reached.
    StepLimit {
        /// Configured step limit.
        limit: u64,
    },
    /// The call depth limit was reached.
    DepthLimit {
        /// Configured depth limit.
        limit: usize,
    },
    /// The source exceeded `max_source_bytes`.
    SourceTooLarge {
        /// Actual source size in bytes.
        bytes: usize,
        /// Configured limit.
        limit: usize,
    },
    /// A host callback failed.
    Host(String),
}

impl JsError {
    /// Returns whether `try...catch` can intercept this error.
    pub(crate) fn is_catchable(&self) -> bool {
        matches!(
            self,
            JsError::Reference(_) | JsError::Type(_) | JsError::Range(_) | JsError::Exception(_)
        )
    }

    /// Converts a catchable error into the JavaScript value bound in `catch`.
    pub(crate) fn to_exception_value(&self) -> Value {
        match self {
            JsError::Exception(value) => value.clone(),
            JsError::Reference(message) => Value::error("ReferenceError", message.clone()),
            JsError::Type(message) => Value::error("TypeError", message.clone()),
            JsError::Range(message) => Value::error("RangeError", message.clone()),
            other => Value::string(other.to_string()),
        }
    }
}

impl fmt::Display for JsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JsError::Syntax { line, message } => {
                write!(f, "SyntaxError at line {line}: {message}")
            }
            JsError::Reference(message) => write!(f, "ReferenceError: {message}"),
            JsError::Type(message) => write!(f, "TypeError: {message}"),
            JsError::Range(message) => write!(f, "RangeError: {message}"),
            JsError::Exception(value) => write!(f, "Uncaught exception: {}", value.to_js_string()),
            JsError::StepLimit { limit } => {
                write!(f, "execution step limit exceeded ({limit} steps)")
            }
            JsError::DepthLimit { limit } => {
                write!(f, "call depth limit exceeded ({limit})")
            }
            JsError::SourceTooLarge { bytes, limit } => {
                write!(f, "source size {bytes} bytes exceeds limit {limit}")
            }
            JsError::Host(message) => write!(f, "host error: {message}"),
        }
    }
}

impl std::error::Error for JsError {}

/// Maximum accepted length in bytes of an element tag name created through
/// `document.createElement`.
pub const MAX_TAG_NAME_LEN: usize = 64;

/// Opaque handle to a DOM element owned by a [`Host`].
///
/// The interpreter treats the value as an opaque identity: handles with the
/// same `ElementId` compare equal (`===`) and are distinct values otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ElementId(
    /// Host-defined numeric identifier.
    pub u64,
);

/// Host interface receiving output from `print` and `console.*` and providing
/// optional DOM access for the global `document` object.
///
/// Only [`Host::log`] is required. The DOM methods have default
/// implementations that report the DOM feature as unsupported (`None`/`false`),
/// so existing output-only hosts keep compiling unchanged:
///
/// - [`Host::document_get_element_by_id`] default `None` makes
///   `document.getElementById(...)` return `null`.
/// - [`Host::element_get_text`] default `None` makes `textContent` reads
///   return `undefined`.
/// - [`Host::element_set_text`] default `false` makes `textContent` writes
///   fail with a host error instead of silently dropping the mutation.
/// - [`Host::element_get_attribute`] default `None` makes attribute reads
///   return `null` (and `id`/`className` return `""`).
/// - [`Host::element_set_attribute`] default `false` makes attribute writes
///   fail with a host error.
/// - [`Host::document_get_title`] default `None` makes `document.title` read
///   as `""`.
/// - [`Host::document_set_title`] default `false` makes `document.title`
///   writes fail with a host error.
/// - [`Host::document_create_element`] default `None` makes
///   `document.createElement(...)` fail with a host error.
/// - [`Host::element_append_child`] and [`Host::element_remove_child`] default
///   `false` make structural DOM mutations fail with a host error.
///
/// Attribute names passed to the attribute hooks are ASCII-lowercased, and
/// tag names passed to [`Host::document_create_element`] are already
/// ASCII-lowercased and validated.
pub trait Host {
    /// Receives one already-formatted message (without trailing newline).
    fn log(&mut self, message: &str);

    /// Looks up the first element with attribute `id` equal to `id`.
    ///
    /// Returning `None` (the default) means the host has no DOM support or no
    /// matching element; scripts observe this as `null`.
    fn document_get_element_by_id(&mut self, _id: &str) -> Option<ElementId> {
        None
    }

    /// Returns the text content of `element`, or `None` when the element is
    /// unknown or the host does not support DOM text reads.
    fn element_get_text(&mut self, _element: ElementId) -> Option<String> {
        None
    }

    /// Replaces the text content of `element`, returning `true` when the
    /// mutation was applied. Returning `false` (the default) causes a host
    /// error in the script.
    fn element_set_text(&mut self, _element: ElementId, _text: &str) -> bool {
        false
    }

    /// Returns the value of ASCII-lowercased attribute `name` on `element`, or
    /// `None` when the attribute/element is missing or unsupported.
    fn element_get_attribute(&mut self, _element: ElementId, _name: &str) -> Option<String> {
        None
    }

    /// Sets ASCII-lowercased attribute `name` on `element` to `value`,
    /// returning `true` when the mutation was applied. Returning `false` (the
    /// default) causes a host error in the script.
    fn element_set_attribute(&mut self, _element: ElementId, _name: &str, _value: &str) -> bool {
        false
    }

    /// Returns the document title, or `None` when unsupported. Scripts see
    /// `None` as the empty string.
    fn document_get_title(&mut self) -> Option<String> {
        None
    }

    /// Replaces the document title, returning `true` when the mutation was
    /// applied. Returning `false` (the default) causes a host error in the
    /// script.
    fn document_set_title(&mut self, _title: &str) -> bool {
        false
    }

    /// Creates a detached element for the validated, ASCII-lowercased `tag`
    /// name and returns its handle. Returning `None` (the default) causes a
    /// host error in the script.
    fn document_create_element(&mut self, _tag: &str) -> Option<ElementId> {
        None
    }

    /// Appends `child` to `parent` (detaching `child` from any previous parent
    /// first), returning `true` when the mutation was applied. Returning
    /// `false` (the default) causes a host error in the script; hosts should
    /// reject unknown handles, non-elements, sibling cycles, and depth-limit
    /// violations.
    fn element_append_child(&mut self, _parent: ElementId, _child: ElementId) -> bool {
        false
    }

    /// Removes `child` from `parent`, returning `true` when the mutation was
    /// applied. Returning `false` (the default) causes a host error in the
    /// script; hosts should reject unknown handles and children that are not
    /// direct children of `parent`.
    fn element_remove_child(&mut self, _parent: ElementId, _child: ElementId) -> bool {
        false
    }
}

/// A [`Host`] that discards all output.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullHost;

impl Host for NullHost {
    fn log(&mut self, _message: &str) {}
}

/// Evaluates `source` with default limits and discards host output.
///
/// Returns the completion value of the last expression statement (or
/// `undefined` when the program has no expression statements).
pub fn eval(source: &str) -> Result<Value, JsError> {
    let mut host = NullHost;
    eval_with_host(source, &JsLimits::default(), &mut host)
}

/// Evaluates `source` with custom limits and discards host output.
pub fn eval_with_limits(source: &str, limits: &JsLimits) -> Result<Value, JsError> {
    let mut host = NullHost;
    eval_with_host(source, limits, &mut host)
}

/// Evaluates `source` with custom limits, forwarding output to `host`.
pub fn eval_with_host(
    source: &str,
    limits: &JsLimits,
    host: &mut dyn Host,
) -> Result<Value, JsError> {
    let mut interp = interpreter::Interpreter::new(*limits, host)?;
    interp.run(source)
}

/// Evaluation result that also reports interpreter step usage.
#[derive(Debug, Clone)]
pub struct EvalReport {
    /// Completion value of the last expression statement (or `undefined`).
    pub value: Value,
    /// Number of interpreter steps executed (at most `limits.max_steps`).
    pub steps: u64,
}

/// Evaluates `source` with custom limits, forwarding output to `host`, and
/// reports the completion value together with the interpreter steps consumed.
///
/// Callers running multiple scripts can use `steps` to enforce a shared
/// execution budget across evaluations.
pub fn eval_with_host_report(
    source: &str,
    limits: &JsLimits,
    host: &mut dyn Host,
) -> Result<EvalReport, JsError> {
    let mut interp = interpreter::Interpreter::new(*limits, host)?;
    let value = interp.run(source)?;
    let steps = interp.steps;
    Ok(EvalReport { value, steps })
}
