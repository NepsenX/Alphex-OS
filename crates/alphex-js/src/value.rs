//! JavaScript value representation and primitive conversions.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use crate::ast::{ArrowBody, Stmt};
use crate::interpreter::{EnvRef, Interpreter};
use crate::{ElementId, JsError};

/// Internal representation of a JavaScript value.
#[derive(Clone)]
pub(crate) enum Inner {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(Rc<String>),
    Array(Rc<RefCell<Vec<Value>>>),
    Object(Rc<RefCell<Vec<(String, Value)>>>),
    Error(Rc<ErrorObject>),
    Function(Rc<FunctionValue>),
    Native(Rc<NativeFunction>),
    Element(ElementId),
    Document,
}

/// A JavaScript value.
///
/// Values are cheap to clone: primitives are copied and reference types use
/// reference-counted handles with shared mutable contents for arrays and
/// objects.
#[derive(Clone)]
pub struct Value(pub(crate) Inner);

/// A JavaScript error object (`name` + `message`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ErrorObject {
    /// Error constructor name such as `TypeError`.
    pub(crate) name: String,
    /// Human-readable error message.
    pub(crate) message: String,
}

/// A callable function body.
#[derive(Debug, Clone)]
pub(crate) enum FunctionBody {
    /// Block body executed as a statement list.
    Block(Vec<Stmt>),
    /// Concise arrow expression body evaluated and returned.
    Expr(Box<crate::ast::Expr>),
}

/// A user-defined function value.
#[derive(Clone)]
pub(crate) struct FunctionValue {
    /// Optional function name.
    pub(crate) name: Option<String>,
    /// Parameter names.
    pub(crate) params: Vec<String>,
    /// Executable body.
    pub(crate) body: FunctionBody,
    /// Captured lexical environment.
    pub(crate) closure: EnvRef,
    /// Whether the function is an arrow function (lexical `this`).
    pub(crate) is_arrow: bool,
}

/// Signature of a built-in native function.
pub(crate) type NativeFn =
    fn(&mut Interpreter<'_>, &Value, &[Value]) -> Result<Value, JsError>;

/// A built-in native function value.
pub(crate) struct NativeFunction {
    /// Function name for diagnostics and `toString`.
    pub(crate) name: &'static str,
    /// Native implementation receiving the interpreter, `this`, and arguments.
    pub(crate) func: NativeFn,
}

impl From<ArrowBody> for FunctionBody {
    fn from(body: ArrowBody) -> Self {
        match body {
            ArrowBody::Block(statements) => FunctionBody::Block(statements),
            ArrowBody::Expr(expr) => FunctionBody::Expr(expr),
        }
    }
}

impl Value {
    /// Returns the JavaScript `undefined` value.
    #[must_use]
    pub fn undefined() -> Self {
        Self(Inner::Undefined)
    }

    /// Returns the JavaScript `null` value.
    #[must_use]
    pub fn null() -> Self {
        Self(Inner::Null)
    }

    /// Creates a boolean value.
    #[must_use]
    pub fn bool(value: bool) -> Self {
        Self(Inner::Bool(value))
    }

    /// Creates a numeric value.
    #[must_use]
    pub fn number(value: f64) -> Self {
        Self(Inner::Number(value))
    }

    /// Creates a string value.
    #[must_use]
    pub fn string(value: impl Into<String>) -> Self {
        Self(Inner::String(Rc::new(value.into())))
    }

    /// Returns whether this is `undefined`.
    #[must_use]
    pub fn is_undefined(&self) -> bool {
        matches!(self.0, Inner::Undefined)
    }

    /// Returns whether this is `null`.
    #[must_use]
    pub fn is_null(&self) -> bool {
        matches!(self.0, Inner::Null)
    }

    /// Returns whether this is `null` or `undefined`.
    #[must_use]
    pub fn is_nullish(&self) -> bool {
        matches!(self.0, Inner::Undefined | Inner::Null)
    }

    /// Returns whether this value is callable.
    #[must_use]
    pub fn is_function(&self) -> bool {
        matches!(self.0, Inner::Function(_) | Inner::Native(_))
    }

    /// Returns the numeric value when this is a number.
    #[must_use]
    pub fn as_number(&self) -> Option<f64> {
        match &self.0 {
            Inner::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// Returns the string slice when this is a string.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match &self.0 {
            Inner::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Returns the boolean value when this is a boolean.
    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match &self.0 {
            Inner::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Converts the value to a JavaScript string using `ToString`.
    #[must_use]
    pub fn to_js_string(&self) -> String {
        match &self.0 {
            Inner::Undefined => "undefined".to_string(),
            Inner::Null => "null".to_string(),
            Inner::Bool(true) => "true".to_string(),
            Inner::Bool(false) => "false".to_string(),
            Inner::Number(n) => number_to_string(*n),
            Inner::String(s) => (**s).clone(),
            Inner::Array(items) => {
                let items = items.borrow();
                let mut out = String::new();
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    if !item.is_nullish() {
                        out.push_str(&item.to_js_string());
                    }
                }
                out
            }
            Inner::Object(_) => "[object Object]".to_string(),
            Inner::Error(error) => format!("{}: {}", error.name, error.message),
            Inner::Function(function) => {
                let name = function.name.as_deref().unwrap_or("");
                format!("function {name}() {{ [code] }}")
            }
            Inner::Native(native) => format!("function {}() {{ [native code] }}", native.name),
            Inner::Element(_) => "[object HTMLElement]".to_string(),
            Inner::Document => "[object HTMLDocument]".to_string(),
        }
    }

    /// Returns the JavaScript `typeof` string for this value.
    #[must_use]
    pub fn type_of(&self) -> &'static str {
        match &self.0 {
            Inner::Undefined => "undefined",
            Inner::Null => "object",
            Inner::Bool(_) => "boolean",
            Inner::Number(_) => "number",
            Inner::String(_) => "string",
            Inner::Array(_)
            | Inner::Object(_)
            | Inner::Error(_)
            | Inner::Element(_)
            | Inner::Document => "object",
            Inner::Function(_) | Inner::Native(_) => "function",
        }
    }

    /// Returns JavaScript truthiness (`ToBoolean`).
    #[must_use]
    pub fn is_truthy(&self) -> bool {
        match &self.0 {
            Inner::Undefined | Inner::Null => false,
            Inner::Bool(b) => *b,
            Inner::Number(n) => *n != 0.0 && !n.is_nan(),
            Inner::String(s) => !s.is_empty(),
            Inner::Array(_)
            | Inner::Object(_)
            | Inner::Error(_)
            | Inner::Function(_)
            | Inner::Native(_)
            | Inner::Element(_)
            | Inner::Document => true,
        }
    }

    pub(crate) fn array(items: Vec<Value>) -> Self {
        Self(Inner::Array(Rc::new(RefCell::new(items))))
    }

    pub(crate) fn object(entries: Vec<(String, Value)>) -> Self {
        Self(Inner::Object(Rc::new(RefCell::new(entries))))
    }

    pub(crate) fn error(name: impl Into<String>, message: impl Into<String>) -> Self {
        Self(Inner::Error(Rc::new(ErrorObject {
            name: name.into(),
            message: message.into(),
        })))
    }

    pub(crate) fn function(function: FunctionValue) -> Self {
        Self(Inner::Function(Rc::new(function)))
    }

    pub(crate) fn native(name: &'static str, func: NativeFn) -> Self {
        Self(Inner::Native(Rc::new(NativeFunction { name, func })))
    }

    pub(crate) fn element(id: ElementId) -> Self {
        Self(Inner::Element(id))
    }

    pub(crate) fn document() -> Self {
        Self(Inner::Document)
    }

    pub(crate) fn as_array(&self) -> Option<Rc<RefCell<Vec<Value>>>> {
        match &self.0 {
            Inner::Array(items) => Some(Rc::clone(items)),
            _ => None,
        }
    }

    pub(crate) fn is_object_like(&self) -> bool {
        matches!(
            self.0,
            Inner::Array(_)
                | Inner::Object(_)
                | Inner::Error(_)
                | Inner::Function(_)
                | Inner::Native(_)
                | Inner::Element(_)
                | Inner::Document
        )
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_js_string())
    }
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Inner::Undefined => write!(f, "undefined"),
            Inner::Null => write!(f, "null"),
            Inner::Bool(b) => write!(f, "{b}"),
            Inner::Number(n) => write!(f, "{n}"),
            Inner::String(s) => write!(f, "{s:?}"),
            Inner::Array(items) => f.debug_list().entries(items.borrow().iter()).finish(),
            Inner::Object(_) => write!(f, "[object Object]"),
            Inner::Error(e) => write!(f, "{}: {}", e.name, e.message),
            Inner::Function(func) => write!(f, "function {:?}", func.name),
            Inner::Native(func) => write!(f, "function {} [native]", func.name),
            Inner::Element(id) => write!(f, "Element({})", id.0),
            Inner::Document => write!(f, "[object HTMLDocument]"),
        }
    }
}

/// Formats a number using JavaScript-like `ToString` rules.
pub(crate) fn number_to_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n == 0.0 {
        return "0".to_string();
    }
    if n.is_infinite() {
        return if n > 0.0 {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    let abs = n.abs();
    if abs >= 1e21 || abs < 1e-6 {
        let formatted = format!("{n:e}");
        // Rust prints `1e21`; JavaScript prints `1e+21`.
        if let Some((mantissa, exponent)) = formatted.split_once('e') {
            if exponent.starts_with('-') {
                return format!("{mantissa}e{exponent}");
            }
            return format!("{mantissa}e+{exponent}");
        }
        return formatted;
    }
    if n.fract() == 0.0 && abs < 9_007_199_254_740_992.0 {
        return format!("{}", n as i64);
    }
    format!("{n}")
}

/// Converts a value to a number following JavaScript `ToNumber` rules.
pub(crate) fn to_number(value: &Value) -> f64 {
    match &value.0 {
        Inner::Undefined => f64::NAN,
        Inner::Null => 0.0,
        Inner::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Inner::Number(n) => *n,
        Inner::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return 0.0;
            }
            if trimmed == "Infinity" || trimmed == "+Infinity" {
                return f64::INFINITY;
            }
            if trimmed == "-Infinity" {
                return f64::NEG_INFINITY;
            }
            if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
                return u64::from_str_radix(hex, 16)
                    .map(|v| v as f64)
                    .unwrap_or(f64::NAN);
            }
            trimmed.parse::<f64>().unwrap_or(f64::NAN)
        }
        Inner::Array(_) => to_number(&Value::string(value.to_js_string())),
        Inner::Object(_)
        | Inner::Error(_)
        | Inner::Function(_)
        | Inner::Native(_)
        | Inner::Element(_)
        | Inner::Document => f64::NAN,
    }
}

/// JavaScript strict equality (`===`).
pub(crate) fn strict_eq(a: &Value, b: &Value) -> bool {
    match (&a.0, &b.0) {
        (Inner::Undefined, Inner::Undefined) => true,
        (Inner::Null, Inner::Null) => true,
        (Inner::Bool(x), Inner::Bool(y)) => x == y,
        (Inner::Number(x), Inner::Number(y)) => x == y,
        (Inner::String(x), Inner::String(y)) => x == y,
        (Inner::Array(x), Inner::Array(y)) => Rc::ptr_eq(x, y),
        (Inner::Object(x), Inner::Object(y)) => Rc::ptr_eq(x, y),
        (Inner::Error(x), Inner::Error(y)) => Rc::ptr_eq(x, y),
        (Inner::Function(x), Inner::Function(y)) => Rc::ptr_eq(x, y),
        (Inner::Native(x), Inner::Native(y)) => Rc::ptr_eq(x, y),
        (Inner::Element(x), Inner::Element(y)) => x == y,
        (Inner::Document, Inner::Document) => true,
        _ => false,
    }
}

/// JavaScript loose equality (`==`).
pub(crate) fn loose_eq(a: &Value, b: &Value) -> bool {
    match (&a.0, &b.0) {
        (Inner::Undefined | Inner::Null, Inner::Undefined | Inner::Null) => true,
        (Inner::Bool(_), _) | (_, Inner::Bool(_)) => to_number(a) == to_number(b),
        (Inner::Number(_), Inner::String(_)) | (Inner::String(_), Inner::Number(_)) => {
            strict_eq(&Value::number(to_number(a)), &Value::number(to_number(b)))
        }
        (Inner::Number(_), Inner::Number(_))
        | (Inner::String(_), Inner::String(_)) => strict_eq(a, b),
        (Inner::Array(_) | Inner::Object(_) | Inner::Error(_), Inner::Number(_) | Inner::String(_)) => {
            invoke_loose_to_primitive(a, b)
        }
        (Inner::Number(_) | Inner::String(_), Inner::Array(_) | Inner::Object(_) | Inner::Error(_)) => {
            invoke_loose_to_primitive(b, a)
        }
        (Inner::Array(_) | Inner::Object(_), Inner::Array(_) | Inner::Object(_)) => {
            invoke_loose_to_primitive(a, b)
        }
        _ => strict_eq(a, b),
    }
}

/// Converts object-like values to strings before a loose comparison.
fn invoke_loose_to_primitive(object: &Value, other: &Value) -> bool {
    let primitive = Value::string(object.to_js_string());
    if let Inner::String(_) = other.0 {
        loose_eq(&primitive, other)
    } else {
        to_number(&primitive) == to_number(other)
    }
}

/// Converts any value to a property key string.
pub(crate) fn property_key(value: &Value) -> String {
    value.to_js_string()
}

/// Returns the argument at `index`, or `undefined`.
pub(crate) fn arg(args: &[Value], index: usize) -> Value {
    args.get(index).cloned().unwrap_or_else(Value::undefined)
}
