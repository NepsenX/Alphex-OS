//! Built-in objects and functions for the Alphex JavaScript subset.

use std::cell::RefCell;
use std::rc::Rc;

use crate::interpreter::Interpreter;
use crate::value::{arg, strict_eq, to_number, Inner, Value};
use crate::JsError;

/// Installs all built-in globals into the interpreter's global environment.
pub(crate) fn install(interp: &mut Interpreter<'_>) -> Result<(), JsError> {
    let define = |name: &str, value: Value| {
        interp
            .global
            .borrow_mut()
            .vars
            .insert(name.to_string(), value);
    };

    define("print", Value::native("print", print));
    define("document", Value::document());
    define(
        "console",
        Value::object(vec![
            ("log".to_string(), Value::native("log", console_log)),
            ("info".to_string(), Value::native("info", console_log)),
            ("debug".to_string(), Value::native("debug", console_log)),
            ("warn".to_string(), Value::native("warn", console_warn)),
            ("error".to_string(), Value::native("error", console_error)),
        ]),
    );
    define(
        "Math",
        Value::object(vec![
            ("PI".to_string(), Value::number(std::f64::consts::PI)),
            ("E".to_string(), Value::number(std::f64::consts::E)),
            ("LN2".to_string(), Value::number(std::f64::consts::LN_2)),
            ("LN10".to_string(), Value::number(std::f64::consts::LN_10)),
            ("abs".to_string(), Value::native("abs", math_abs)),
            ("floor".to_string(), Value::native("floor", math_floor)),
            ("ceil".to_string(), Value::native("ceil", math_ceil)),
            ("round".to_string(), Value::native("round", math_round)),
            ("trunc".to_string(), Value::native("trunc", math_trunc)),
            ("sqrt".to_string(), Value::native("sqrt", math_sqrt)),
            ("pow".to_string(), Value::native("pow", math_pow)),
            ("min".to_string(), Value::native("min", math_min)),
            ("max".to_string(), Value::native("max", math_max)),
            ("sign".to_string(), Value::native("sign", math_sign)),
        ]),
    );
    define("Array", Value::native("Array", array_constructor));
    define("Object", Value::native("Object", object_constructor));
    define("Number", Value::native("Number", number_constructor));
    define("String", Value::native("String", string_constructor));
    define("Boolean", Value::native("Boolean", boolean_constructor));
    define("parseInt", Value::native("parseInt", parse_int));
    define("parseFloat", Value::native("parseFloat", parse_float));
    define("isNaN", Value::native("isNaN", global_is_nan));
    define("isFinite", Value::native("isFinite", global_is_finite));
    define("Error", Value::native("Error", error_constructor));
    define("TypeError", Value::native("TypeError", type_error_constructor));
    define("RangeError", Value::native("RangeError", range_error_constructor));
    define(
        "ReferenceError",
        Value::native("ReferenceError", reference_error_constructor),
    );
    define("NaN", Value::number(f64::NAN));
    define("Infinity", Value::number(f64::INFINITY));
    define("undefined", Value::undefined());
    Ok(())
}

// ---------------------------------------------------------------------------
// Output helpers
// ---------------------------------------------------------------------------

/// Joins arguments with single spaces using `ToString`.
fn format_args(args: &[Value]) -> String {
    let mut out = String::new();
    for (index, value) in args.iter().enumerate() {
        if index > 0 {
            out.push(' ');
        }
        out.push_str(&value.to_js_string());
    }
    out
}

fn print(interp: &mut Interpreter<'_>, _this: &Value, args: &[Value]) -> Result<Value, JsError> {
    let message = format_args(args);
    interp.host.log(&message);
    Ok(Value::undefined())
}

fn console_log(
    interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let message = format_args(args);
    interp.host.log(&message);
    Ok(Value::undefined())
}

fn console_warn(
    interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let message = format!("warn: {}", format_args(args));
    interp.host.log(&message);
    Ok(Value::undefined())
}

fn console_error(
    interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let message = format!("error: {}", format_args(args));
    interp.host.log(&message);
    Ok(Value::undefined())
}

// ---------------------------------------------------------------------------
// DOM bridge
// ---------------------------------------------------------------------------

pub(crate) fn document_get_element_by_id(
    interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let id = arg(args, 0).to_js_string();
    interp.check_string_len(id.len())?;
    match interp.host.document_get_element_by_id(&id) {
        Some(element) => Ok(Value::element(element)),
        None => Ok(Value::null()),
    }
}

/// Whether `tag` is an acceptable lowercased element tag name for
/// `document.createElement`.
fn valid_tag_name(tag: &str) -> bool {
    if tag.is_empty() || tag.len() > crate::MAX_TAG_NAME_LEN {
        return false;
    }
    let mut chars = tag.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ':'))
}

pub(crate) fn document_create_element(
    interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let raw_tag = arg(args, 0).to_js_string();
    interp.check_string_len(raw_tag.len())?;
    let tag = raw_tag.to_ascii_lowercase();
    if !valid_tag_name(&tag) {
        return Err(interp.type_error(format!(
            "invalid element tag name '{raw_tag}'"
        )));
    }
    match interp.host.document_create_element(&tag) {
        Some(element) => Ok(Value::element(element)),
        None => Err(JsError::Host(format!(
            "element creation for tag '{tag}' was rejected by the host"
        ))),
    }
}

fn element_handle(interp: &Interpreter<'_>, this: &Value) -> Result<crate::ElementId, JsError> {
    match &this.0 {
        Inner::Element(id) => Ok(*id),
        _ => Err(interp.type_error("DOM method called on a non-element value")),
    }
}

fn element_argument(
    interp: &Interpreter<'_>,
    args: &[Value],
    method: &str,
) -> Result<(Value, crate::ElementId), JsError> {
    let value = arg(args, 0);
    let id = match &value.0 {
        Inner::Element(id) => *id,
        _ => return Err(interp.type_error(format!("{method} requires an element argument"))),
    };
    Ok((value, id))
}

pub(crate) fn element_append_child(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let parent = element_handle(interp, this)?;
    let (child_value, child) = element_argument(interp, args, "appendChild")?;
    if interp.host.element_append_child(parent, child) {
        Ok(child_value)
    } else {
        Err(JsError::Host(
            "element appendChild was rejected by the host".to_string(),
        ))
    }
}

pub(crate) fn element_remove_child(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let parent = element_handle(interp, this)?;
    let (child_value, child) = element_argument(interp, args, "removeChild")?;
    if interp.host.element_remove_child(parent, child) {
        Ok(child_value)
    } else {
        Err(JsError::Host(
            "element removeChild was rejected by the host".to_string(),
        ))
    }
}

pub(crate) fn element_get_attribute(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let element = element_handle(interp, this)?;
    let raw_name = arg(args, 0).to_js_string();
    interp.check_string_len(raw_name.len())?;
    let name = raw_name.to_ascii_lowercase();
    match interp.host.element_get_attribute(element, &name) {
        Some(value) => {
            interp.check_string_len(value.len())?;
            Ok(Value::string(value))
        }
        None => Ok(Value::null()),
    }
}

pub(crate) fn element_set_attribute(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let element = element_handle(interp, this)?;
    let raw_name = arg(args, 0).to_js_string();
    interp.check_string_len(raw_name.len())?;
    let name = raw_name.to_ascii_lowercase();
    let value = arg(args, 1).to_js_string();
    interp.check_string_len(value.len())?;
    interp.set_element_attribute(element, &name, &value)?;
    Ok(Value::undefined())
}

// ---------------------------------------------------------------------------
// Math
// ---------------------------------------------------------------------------

fn math_abs(_interp: &mut Interpreter<'_>, _this: &Value, args: &[Value]) -> Result<Value, JsError> {
    Ok(Value::number(to_number(&arg(args, 0)).abs()))
}

fn math_floor(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    Ok(Value::number(to_number(&arg(args, 0)).floor()))
}

fn math_ceil(_interp: &mut Interpreter<'_>, _this: &Value, args: &[Value]) -> Result<Value, JsError> {
    Ok(Value::number(to_number(&arg(args, 0)).ceil()))
}

fn math_round(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let n = to_number(&arg(args, 0));
    let rounded = if n.is_nan() || n.is_infinite() {
        n
    } else {
        (n + 0.5).floor()
    };
    Ok(Value::number(rounded))
}

fn math_trunc(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    Ok(Value::number(to_number(&arg(args, 0)).trunc()))
}

fn math_sqrt(_interp: &mut Interpreter<'_>, _this: &Value, args: &[Value]) -> Result<Value, JsError> {
    Ok(Value::number(to_number(&arg(args, 0)).sqrt()))
}

fn math_pow(_interp: &mut Interpreter<'_>, _this: &Value, args: &[Value]) -> Result<Value, JsError> {
    Ok(Value::number(
        to_number(&arg(args, 0)).powf(to_number(&arg(args, 1))),
    ))
}

fn math_min(_interp: &mut Interpreter<'_>, _this: &Value, args: &[Value]) -> Result<Value, JsError> {
    let mut result = f64::INFINITY;
    for value in args {
        let n = to_number(value);
        if n.is_nan() {
            return Ok(Value::number(f64::NAN));
        }
        if n < result || (n == 0.0 && result == 0.0 && n.is_sign_negative()) {
            result = n;
        }
    }
    Ok(Value::number(result))
}

fn math_max(_interp: &mut Interpreter<'_>, _this: &Value, args: &[Value]) -> Result<Value, JsError> {
    let mut result = f64::NEG_INFINITY;
    for value in args {
        let n = to_number(value);
        if n.is_nan() {
            return Ok(Value::number(f64::NAN));
        }
        if n > result || (n == 0.0 && result == 0.0 && !n.is_sign_negative()) {
            result = n;
        }
    }
    Ok(Value::number(result))
}

fn math_sign(_interp: &mut Interpreter<'_>, _this: &Value, args: &[Value]) -> Result<Value, JsError> {
    let n = to_number(&arg(args, 0));
    let result = if n.is_nan() {
        f64::NAN
    } else if n > 0.0 {
        1.0
    } else if n < 0.0 {
        -1.0
    } else {
        n
    };
    Ok(Value::number(result))
}

// ---------------------------------------------------------------------------
// Constructors and global functions
// ---------------------------------------------------------------------------

fn number_constructor(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    if args.is_empty() {
        Ok(Value::number(0.0))
    } else {
        Ok(Value::number(to_number(&args[0])))
    }
}

fn string_constructor(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    if args.is_empty() {
        Ok(Value::string(String::new()))
    } else {
        Ok(Value::string(args[0].to_js_string()))
    }
}

fn boolean_constructor(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    Ok(Value::bool(args.first().is_some_and(Value::is_truthy)))
}

fn parse_int(_interp: &mut Interpreter<'_>, _this: &Value, args: &[Value]) -> Result<Value, JsError> {
    let text = arg(args, 0).to_js_string();
    let mut s = text.trim_start();
    let mut sign = 1.0f64;
    if let Some(rest) = s.strip_prefix('-') {
        sign = -1.0;
        s = rest;
    } else if let Some(rest) = s.strip_prefix('+') {
        s = rest;
    }
    let radix_arg = args.get(1).map(to_number);
    let mut radix = match radix_arg {
        None => 0,
        Some(n) if n.is_nan() || n == 0.0 => 0,
        Some(n) => {
            if !n.is_finite() || n < 2.0 || n > 36.0 {
                return Ok(Value::number(f64::NAN));
            }
            n.trunc() as u32
        }
    };
    if radix == 0 {
        if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            radix = 16;
            s = hex;
        } else {
            radix = 10;
        }
    } else if radix == 16 {
        if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            s = hex;
        }
    }
    let mut value = 0.0f64;
    let mut digits = 0usize;
    for ch in s.chars() {
        let Some(digit) = ch.to_digit(radix) else {
            break;
        };
        value = value * f64::from(radix) + f64::from(digit);
        digits += 1;
    }
    if digits == 0 {
        return Ok(Value::number(f64::NAN));
    }
    Ok(Value::number(sign * value))
}

fn parse_float(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let text = arg(args, 0).to_js_string();
    let trimmed = text.trim_start();
    let mut prefix = String::new();
    for (index, ch) in trimmed.chars().enumerate() {
        let allowed = match ch {
            '0'..='9' => true,
            '+' | '-' => index == 0,
            '.' => !prefix.contains('.') && !prefix.contains('e') && !prefix.contains('E'),
            'e' | 'E' => {
                !prefix.contains('e')
                    && !prefix.contains('E')
                    && prefix.chars().any(|c| c.is_ascii_digit())
            }
            _ => false,
        };
        if !allowed {
            break;
        }
        prefix.push(ch);
    }
    if let Ok(n) = prefix.parse::<f64>() {
        return Ok(Value::number(n));
    }
    if let Some(rest) = prefix.strip_suffix(['e', 'E']) {
        if let Ok(n) = rest.parse::<f64>() {
            return Ok(Value::number(n));
        }
    }
    if prefix.is_empty() || prefix == "+" || prefix == "-" || prefix == "." {
        return Ok(Value::number(f64::NAN));
    }
    Ok(Value::number(f64::NAN))
}

fn global_is_nan(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    Ok(Value::bool(to_number(&arg(args, 0)).is_nan()))
}

fn global_is_finite(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    Ok(Value::bool(to_number(&arg(args, 0)).is_finite()))
}

fn error_message(args: &[Value]) -> String {
    match args.first() {
        None => String::new(),
        Some(value) if value.is_undefined() => String::new(),
        Some(value) => value.to_js_string(),
    }
}

fn error_constructor(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    Ok(Value::error("Error", error_message(args)))
}

fn type_error_constructor(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    Ok(Value::error("TypeError", error_message(args)))
}

fn range_error_constructor(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    Ok(Value::error("RangeError", error_message(args)))
}

fn reference_error_constructor(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    Ok(Value::error("ReferenceError", error_message(args)))
}

// ---------------------------------------------------------------------------
// Array
// ---------------------------------------------------------------------------

fn array_constructor(
    interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    if args.len() == 1 {
        if let Inner::Number(n) = args[0].0 {
            if !n.is_finite() || n < 0.0 || n.fract() != 0.0 {
                return Err(interp.range_error("Invalid array length"));
            }
            if n > interp.limits.max_array_length as f64 {
                return Err(interp.range_error(format!(
                    "array length {n} exceeds limit {}",
                    interp.limits.max_array_length
                )));
            }
            return Ok(Value::array(vec![Value::undefined(); n as usize]));
        }
    }
    if args.len() > interp.limits.max_array_length {
        return Err(interp.range_error(format!(
            "array length {} exceeds limit {}",
            args.len(),
            interp.limits.max_array_length
        )));
    }
    Ok(Value::array(args.to_vec()))
}

/// `Array.isArray(value)` static.
pub(crate) fn array_is_array(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    Ok(Value::bool(args.first().is_some_and(|v| v.as_array().is_some())))
}

fn this_array(this: &Value) -> Result<Rc<RefCell<Vec<Value>>>, JsError> {
    this.as_array()
        .ok_or_else(|| JsError::Type("Array method called on a non-array value".to_string()))
}

fn callback_arg(args: &[Value]) -> Result<Value, JsError> {
    let callback = arg(args, 0);
    if !callback.is_function() {
        return Err(JsError::Type("callback is not a function".to_string()));
    }
    Ok(callback)
}

fn array_push(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let items = this_array(this)?;
    let new_len = items.borrow().len().saturating_add(args.len());
    if new_len > interp.limits.max_array_length {
        return Err(interp.range_error(format!(
            "array length {new_len} exceeds limit {}",
            interp.limits.max_array_length
        )));
    }
    items.borrow_mut().extend_from_slice(args);
    Ok(Value::number(items.borrow().len() as f64))
}

fn array_pop(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    _args: &[Value],
) -> Result<Value, JsError> {
    let items = this_array(this)?;
    Ok(items.borrow_mut().pop().unwrap_or_else(Value::undefined))
}

fn array_shift(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    _args: &[Value],
) -> Result<Value, JsError> {
    let items = this_array(this)?;
    let mut borrowed = items.borrow_mut();
    if borrowed.is_empty() {
        Ok(Value::undefined())
    } else {
        Ok(borrowed.remove(0))
    }
}

fn array_unshift(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let items = this_array(this)?;
    let new_len = items.borrow().len().saturating_add(args.len());
    if new_len > interp.limits.max_array_length {
        return Err(interp.range_error(format!(
            "array length {new_len} exceeds limit {}",
            interp.limits.max_array_length
        )));
    }
    let mut borrowed = items.borrow_mut();
    let mut combined = Vec::with_capacity(new_len);
    combined.extend_from_slice(args);
    combined.append(&mut borrowed);
    *borrowed = combined;
    Ok(Value::number(borrowed.len() as f64))
}

fn array_join(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let items = this_array(this)?;
    let separator = match args.first() {
        Some(value) if !value.is_undefined() => value.to_js_string(),
        _ => ",".to_string(),
    };
    let snapshot = items.borrow().clone();
    let mut out = String::new();
    for (index, item) in snapshot.iter().enumerate() {
        if index > 0 {
            out.push_str(&separator);
        }
        if !item.is_nullish() {
            out.push_str(&item.to_js_string());
        }
        interp.check_string_len(out.len())?;
    }
    Ok(Value::string(out))
}

fn resolve_relative_index(value: &Value, len: usize, default: usize) -> usize {
    if value.is_undefined() {
        return default;
    }
    let n = to_number(value);
    if n.is_nan() {
        return 0;
    }
    let trunc = n.trunc();
    if trunc < 0.0 {
        let from_end = len as f64 + trunc;
        if from_end <= 0.0 {
            0
        } else {
            (from_end as usize).min(len)
        }
    } else if trunc >= len as f64 {
        len
    } else {
        trunc as usize
    }
}

fn array_slice(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let items = this_array(this)?;
    let borrowed = items.borrow();
    let len = borrowed.len();
    let start = resolve_relative_index(&arg(args, 0), len, 0);
    let end = resolve_relative_index(&arg(args, 1), len, len);
    let result = if start < end {
        borrowed[start..end].to_vec()
    } else {
        Vec::new()
    };
    if result.len() > interp.limits.max_array_length {
        return Err(interp.range_error("array slice exceeds array length limit"));
    }
    Ok(Value::array(result))
}

fn array_index_of(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let items = this_array(this)?;
    let borrowed = items.borrow();
    let needle = arg(args, 0);
    let len = borrowed.len();
    let mut start = args.get(1).map(to_number).unwrap_or(0.0);
    if start.is_nan() {
        start = 0.0;
    }
    let start = if start < 0.0 {
        (len as f64 + start.trunc()).max(0.0) as usize
    } else {
        (start.trunc() as usize).min(len)
    };
    for (index, item) in borrowed.iter().enumerate().skip(start) {
        if strict_eq(item, &needle) {
            return Ok(Value::number(index as f64));
        }
    }
    Ok(Value::number(-1.0))
}

fn array_includes(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let items = this_array(this)?;
    let borrowed = items.borrow();
    let needle = arg(args, 0);
    let found = borrowed.iter().any(|item| strict_eq(item, &needle));
    Ok(Value::bool(found))
}

fn array_map(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let items = this_array(this)?;
    let callback = callback_arg(args)?;
    let snapshot = items.borrow().clone();
    if snapshot.len() > interp.limits.max_array_length {
        return Err(interp.range_error("array map result exceeds array length limit"));
    }
    let mut out = Vec::with_capacity(snapshot.len());
    for (index, item) in snapshot.iter().enumerate() {
        let value = interp.call_value(
            &callback,
            &Value::undefined(),
            &[
                item.clone(),
                Value::number(index as f64),
                this.clone(),
            ],
        )?;
        out.push(value);
    }
    Ok(Value::array(out))
}

fn array_filter(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let items = this_array(this)?;
    let callback = callback_arg(args)?;
    let snapshot = items.borrow().clone();
    let mut out = Vec::new();
    for (index, item) in snapshot.iter().enumerate() {
        let keep = interp.call_value(
            &callback,
            &Value::undefined(),
            &[
                item.clone(),
                Value::number(index as f64),
                this.clone(),
            ],
        )?;
        if keep.is_truthy() {
            out.push(item.clone());
        }
    }
    Ok(Value::array(out))
}

fn array_for_each(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let items = this_array(this)?;
    let callback = callback_arg(args)?;
    let snapshot = items.borrow().clone();
    for (index, item) in snapshot.iter().enumerate() {
        interp.call_value(
            &callback,
            &Value::undefined(),
            &[
                item.clone(),
                Value::number(index as f64),
                this.clone(),
            ],
        )?;
    }
    Ok(Value::undefined())
}

fn array_reduce(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let items = this_array(this)?;
    let callback = callback_arg(args)?;
    let snapshot = items.borrow().clone();
    let mut iter = snapshot.into_iter().enumerate();
    let mut accumulator = if args.len() >= 2 {
        args[1].clone()
    } else {
        match iter.next() {
            Some((_, first)) => first,
            None => {
                return Err(interp.type_error("Reduce of empty array with no initial value"));
            }
        }
    };
    for (index, item) in iter {
        accumulator = interp.call_value(
            &callback,
            &Value::undefined(),
            &[
                accumulator,
                item,
                Value::number(index as f64),
                this.clone(),
            ],
        )?;
    }
    Ok(accumulator)
}

fn array_some(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let items = this_array(this)?;
    let callback = callback_arg(args)?;
    let snapshot = items.borrow().clone();
    for (index, item) in snapshot.iter().enumerate() {
        let value = interp.call_value(
            &callback,
            &Value::undefined(),
            &[item.clone(), Value::number(index as f64), this.clone()],
        )?;
        if value.is_truthy() {
            return Ok(Value::bool(true));
        }
    }
    Ok(Value::bool(false))
}

fn array_every(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let items = this_array(this)?;
    let callback = callback_arg(args)?;
    let snapshot = items.borrow().clone();
    for (index, item) in snapshot.iter().enumerate() {
        let value = interp.call_value(
            &callback,
            &Value::undefined(),
            &[item.clone(), Value::number(index as f64), this.clone()],
        )?;
        if !value.is_truthy() {
            return Ok(Value::bool(false));
        }
    }
    Ok(Value::bool(true))
}

fn array_reverse(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    _args: &[Value],
) -> Result<Value, JsError> {
    let items = this_array(this)?;
    items.borrow_mut().reverse();
    Ok(this.clone())
}

fn array_concat(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let items = this_array(this)?;
    let mut out = items.borrow().clone();
    for value in args {
        if let Some(other) = value.as_array() {
            out.extend(other.borrow().iter().cloned());
        } else {
            out.push(value.clone());
        }
        if out.len() > interp.limits.max_array_length {
            return Err(interp.range_error("array concat result exceeds array length limit"));
        }
    }
    Ok(Value::array(out))
}

/// Returns the native function for an array method name, if any.
pub(crate) fn array_method(name: &str) -> Option<Value> {
    let native = |n: &'static str, f| Some(Value::native(n, f));
    match name {
        "push" => native("push", array_push),
        "pop" => native("pop", array_pop),
        "shift" => native("shift", array_shift),
        "unshift" => native("unshift", array_unshift),
        "join" => native("join", array_join),
        "slice" => native("slice", array_slice),
        "indexOf" => native("indexOf", array_index_of),
        "includes" => native("includes", array_includes),
        "map" => native("map", array_map),
        "filter" => native("filter", array_filter),
        "forEach" => native("forEach", array_for_each),
        "reduce" => native("reduce", array_reduce),
        "some" => native("some", array_some),
        "every" => native("every", array_every),
        "reverse" => native("reverse", array_reverse),
        "concat" => native("concat", array_concat),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Object
// ---------------------------------------------------------------------------

fn object_constructor(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    match args.first() {
        Some(value) if value.is_object_like() => Ok(value.clone()),
        _ => Ok(Value::object(Vec::new())),
    }
}

/// `Object.keys(value)` static.
pub(crate) fn object_keys(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let value = arg(args, 0);
    let keys: Vec<Value> = match &value.0 {
        Inner::Object(props) => props
            .borrow()
            .iter()
            .map(|(key, _)| Value::string(key.clone()))
            .collect(),
        Inner::Array(items) => (0..items.borrow().len())
            .map(|index| Value::string(index.to_string()))
            .collect(),
        Inner::String(s) => (0..s.chars().count())
            .map(|index| Value::string(index.to_string()))
            .collect(),
        Inner::Undefined | Inner::Null => {
            return Err(JsError::Type(
                "Cannot convert undefined or null to object".to_string(),
            ));
        }
        _ => Vec::new(),
    };
    Ok(Value::array(keys))
}

// ---------------------------------------------------------------------------
// String
// ---------------------------------------------------------------------------

fn this_string(this: &Value) -> String {
    this.to_js_string()
}

fn string_char_at(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let s = this_string(this);
    let index = to_number(&arg(args, 0));
    if !index.is_finite() || index < 0.0 {
        return Ok(Value::string(String::new()));
    }
    let index = index.trunc() as usize;
    let ch = s.chars().nth(index).map(String::from).unwrap_or_default();
    Ok(Value::string(ch))
}

fn string_char_code_at(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let s = this_string(this);
    let index = to_number(&arg(args, 0));
    if !index.is_finite() || index < 0.0 {
        return Ok(Value::number(f64::NAN));
    }
    match s.chars().nth(index.trunc() as usize) {
        Some(ch) => Ok(Value::number(ch as u32 as f64)),
        None => Ok(Value::number(f64::NAN)),
    }
}

fn string_slice(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let s = this_string(this);
    let chars: Vec<char> = s.chars().collect();
    let len = chars.len();
    let start = resolve_relative_index(&arg(args, 0), len, 0);
    let end = resolve_relative_index(&arg(args, 1), len, len);
    let out: String = if start < end {
        chars[start..end].iter().collect()
    } else {
        String::new()
    };
    Ok(Value::string(out))
}

fn string_substring(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let s = this_string(this);
    let chars: Vec<char> = s.chars().collect();
    let len = chars.len();
    let clamp = |value: &Value, default: usize| -> usize {
        if value.is_undefined() {
            return default;
        }
        let n = to_number(value);
        if n.is_nan() || n <= 0.0 {
            0
        } else if n >= len as f64 {
            len
        } else {
            n.trunc() as usize
        }
    };
    let mut start = clamp(&arg(args, 0), 0);
    let mut end = clamp(&arg(args, 1), len);
    if start > end {
        std::mem::swap(&mut start, &mut end);
    }
    let out: String = chars[start..end].iter().collect();
    Ok(Value::string(out))
}

fn char_index_of(s: &str, needle: &str, from: usize) -> i64 {
    let total_chars = s.chars().count();
    if from > total_chars {
        return if needle.is_empty() {
            total_chars as i64
        } else {
            -1
        };
    }
    let byte_start = s
        .char_indices()
        .nth(from)
        .map(|(idx, _)| idx)
        .unwrap_or(s.len());
    match s[byte_start..].find(needle) {
        Some(offset) => {
            let prefix_chars = s[byte_start..byte_start + offset].chars().count();
            (from + prefix_chars) as i64
        }
        None => -1,
    }
}

fn string_index_of(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let s = this_string(this);
    let needle = arg(args, 0).to_js_string();
    let from_num = args.get(1).map(to_number).unwrap_or(0.0);
    let from = if !from_num.is_finite() || from_num <= 0.0 {
        0
    } else {
        from_num.trunc() as usize
    };
    Ok(Value::number(char_index_of(&s, &needle, from) as f64))
}

fn string_includes(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let s = this_string(this);
    let needle = arg(args, 0).to_js_string();
    let from_num = args.get(1).map(to_number).unwrap_or(0.0);
    let from = if !from_num.is_finite() || from_num <= 0.0 {
        0
    } else {
        from_num.trunc() as usize
    };
    Ok(Value::bool(char_index_of(&s, &needle, from) >= 0))
}

fn string_starts_with(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let s = this_string(this);
    let needle = arg(args, 0).to_js_string();
    let from_num = args.get(1).map(to_number).unwrap_or(0.0);
    let from = if !from_num.is_finite() || from_num <= 0.0 {
        0
    } else {
        (from_num.trunc() as usize).min(s.chars().count())
    };
    let byte_start = s
        .char_indices()
        .nth(from)
        .map(|(idx, _)| idx)
        .unwrap_or(s.len());
    Ok(Value::bool(s[byte_start..].starts_with(&needle)))
}

fn string_ends_with(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let s = this_string(this);
    let needle = arg(args, 0).to_js_string();
    let total_chars = s.chars().count();
    let end_num = args.get(1).map(to_number);
    let end = match end_num {
        None => total_chars,
        Some(n) if n.is_nan() || n <= 0.0 => 0,
        Some(n) if n >= total_chars as f64 => total_chars,
        Some(n) => n.trunc() as usize,
    };
    let byte_end = s
        .char_indices()
        .nth(end)
        .map(|(idx, _)| idx)
        .unwrap_or(s.len());
    Ok(Value::bool(s[..byte_end].ends_with(&needle)))
}

fn string_to_upper(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    _args: &[Value],
) -> Result<Value, JsError> {
    Ok(Value::string(this_string(this).to_uppercase()))
}

fn string_to_lower(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    _args: &[Value],
) -> Result<Value, JsError> {
    Ok(Value::string(this_string(this).to_lowercase()))
}

fn string_trim(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    _args: &[Value],
) -> Result<Value, JsError> {
    Ok(Value::string(this_string(this).trim().to_string()))
}

fn string_split(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let s = this_string(this);
    let parts: Vec<String> = match args.first() {
        None => vec![s],
        Some(sep) if sep.is_undefined() => vec![s],
        Some(sep) => {
            let separator = sep.to_js_string();
            if separator.is_empty() {
                s.chars().map(String::from).collect()
            } else {
                s.split(&separator).map(str::to_string).collect()
            }
        }
    };
    if parts.len() > interp.limits.max_array_length {
        return Err(interp.range_error("split result exceeds array length limit"));
    }
    Ok(Value::array(parts.into_iter().map(Value::string).collect()))
}

fn string_repeat(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let s = this_string(this);
    let n = to_number(&arg(args, 0));
    if !n.is_finite() || n < 0.0 {
        return Err(interp.range_error("Invalid count value"));
    }
    let count = n.trunc() as usize;
    let total = s.len().saturating_mul(count);
    interp.check_string_len(total)?;
    let mut out = String::with_capacity(total);
    for _ in 0..count {
        out.push_str(&s);
    }
    Ok(Value::string(out))
}

fn string_replace(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let s = this_string(this);
    let search = arg(args, 0).to_js_string();
    let replacement = arg(args, 1).to_js_string();
    let out = if search.is_empty() {
        let mut result = String::with_capacity(s.len() + replacement.len());
        result.push_str(&replacement);
        result.push_str(&s);
        result
    } else if let Some(index) = s.find(&search) {
        let mut result = String::with_capacity(s.len() - search.len() + replacement.len());
        result.push_str(&s[..index]);
        result.push_str(&replacement);
        result.push_str(&s[index + search.len()..]);
        result
    } else {
        s
    };
    interp.check_string_len(out.len())?;
    Ok(Value::string(out))
}

fn string_to_string(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    _args: &[Value],
) -> Result<Value, JsError> {
    Ok(Value::string(this.to_js_string()))
}

/// Returns the native function for a string method name, if any.
pub(crate) fn string_method(name: &str) -> Option<Value> {
    let native = |n: &'static str, f| Some(Value::native(n, f));
    match name {
        "charAt" => native("charAt", string_char_at),
        "charCodeAt" => native("charCodeAt", string_char_code_at),
        "slice" => native("slice", string_slice),
        "substring" => native("substring", string_substring),
        "indexOf" => native("indexOf", string_index_of),
        "includes" => native("includes", string_includes),
        "startsWith" => native("startsWith", string_starts_with),
        "endsWith" => native("endsWith", string_ends_with),
        "toUpperCase" => native("toUpperCase", string_to_upper),
        "toLowerCase" => native("toLowerCase", string_to_lower),
        "trim" => native("trim", string_trim),
        "split" => native("split", string_split),
        "repeat" => native("repeat", string_repeat),
        "replace" => native("replace", string_replace),
        "toString" => native("toString", string_to_string),
        _ => None,
    }
}
