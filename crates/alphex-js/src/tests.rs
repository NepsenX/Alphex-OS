use super::*;

struct CaptureHost {
    lines: Vec<String>,
}

impl Host for CaptureHost {
    fn log(&mut self, message: &str) {
        self.lines.push(message.to_string());
    }
}

fn run(source: &str) -> Value {
    eval(source).unwrap_or_else(|error| panic!("eval failed: {error}\nsource:\n{source}"))
}

fn run_host(source: &str) -> (Value, Vec<String>) {
    let mut host = CaptureHost { lines: Vec::new() };
    let value = eval_with_host(source, &JsLimits::default(), &mut host)
        .unwrap_or_else(|error| panic!("eval failed: {error}\nsource:\n{source}"));
    (value, host.lines)
}

fn run_limits(source: &str, limits: JsLimits) -> Result<Value, JsError> {
    eval_with_limits(source, &limits)
}

fn err(source: &str) -> JsError {
    eval(source).expect_err("expected evaluation error")
}

fn num(source: &str) -> f64 {
    run(source)
        .as_number()
        .unwrap_or_else(|| panic!("expected number from {source:?}"))
}

fn text(source: &str) -> String {
    run(source).to_js_string()
}

fn js_bool(source: &str) -> bool {
    match run(source).as_bool() {
        Some(value) => value,
        None => panic!("expected boolean from {source:?}"),
    }
}

// 1
#[test]
fn arithmetic_precedence_and_associativity() {
    assert_eq!(num("1 + 2 * 3"), 7.0);
    assert_eq!(num("(1 + 2) * 3"), 9.0);
    assert_eq!(num("10 - 3 - 2"), 5.0);
    assert_eq!(num("2 ** 3 ** 2"), 512.0);
    assert_eq!(num("7 % 4"), 3.0);
    assert_eq!(num("-7 % 4"), -3.0);
    assert_eq!(num("1 / 2"), 0.5);
    assert_eq!(num("1 / 0"), f64::INFINITY);
    assert!(num("0 / 0").is_nan());
    assert_eq!(num("1.5 * 2"), 3.0);
}

// 2
#[test]
fn numeric_literals_hex_float_and_exponent() {
    assert_eq!(num("0xff"), 255.0);
    assert_eq!(num("0X10"), 16.0);
    assert_eq!(num("1e3"), 1000.0);
    assert_eq!(num("1.5e-2"), 0.015);
    assert_eq!(num(".5 + .25"), 0.75);
    assert_eq!(num("42."), 42.0);
}

// 3
#[test]
fn unary_operators() {
    assert!(js_bool("!0") && js_bool("!''") && js_bool("!null"));
    assert!(js_bool("!false") && js_bool("!undefined") && js_bool("!NaN"));
    assert!(js_bool("!'x'") == false);
    assert_eq!(num("-'5'"), -5.0);
    assert_eq!(num("+'42'"), 42.0);
    assert!(num("+'abc'").is_nan());
    assert_eq!(num("~5"), -6.0);
    assert!(run("void 123").is_undefined());
    assert_eq!(text("typeof 1"), "number");
    assert_eq!(text("typeof 'x'"), "string");
    assert_eq!(text("typeof true"), "boolean");
    assert_eq!(text("typeof undefined"), "undefined");
    assert_eq!(text("typeof null"), "object");
    assert_eq!(text("typeof []"), "object");
    assert_eq!(text("typeof ({})"), "object");
    assert_eq!(text("typeof function() {}"), "function");
    assert_eq!(text("typeof missingIdentifier"), "undefined");
}

// 4
#[test]
fn bitwise_and_shift_operators() {
    assert_eq!(num("5 & 3"), 1.0);
    assert_eq!(num("5 | 2"), 7.0);
    assert_eq!(num("5 ^ 3"), 6.0);
    assert_eq!(num("1 << 4"), 16.0);
    assert_eq!(num("-8 >> 1"), -4.0);
    assert_eq!(num("-1 >>> 1"), 2147483647.0);
    assert_eq!(num("1 << 33"), 2.0, "shift count is masked to 5 bits");
    assert_eq!(num("4294967296 | 0"), 0.0, "ToInt32 wraps modulo 2^32");
    assert_eq!(num("4294967295 | 0"), -1.0);
}

// 5
#[test]
fn comparisons_and_nan_semantics() {
    assert!(js_bool("1 < 2 && 2 <= 2 && 3 > 2 && 3 >= 3"));
    assert!(js_bool("'abc' < 'abd'"));
    assert!(js_bool("'10' < '9'"), "string comparison is lexicographic");
    assert!(js_bool("10 > '9'"), "mixed comparison coerces to number");
    assert!(!js_bool("NaN === NaN"));
    assert!(!js_bool("NaN < 1 || NaN > 1 || NaN == 1"));
    assert!(js_bool("NaN != 1"));
}

// 6
#[test]
fn strict_and_loose_equality() {
    assert!(js_bool("1 === 1"));
    assert!(!js_bool("1 === '1'"));
    assert!(js_bool("1 == '1'"));
    assert!(js_bool("null == undefined"));
    assert!(!js_bool("null === undefined"));
    assert!(js_bool("0 == false"));
    assert!(js_bool("'' == 0"));
    assert!(js_bool("[] == ''"));
    assert!(js_bool("[1] == 1"));
    assert!(js_bool("null == 0") == false);
    let same = run("const a = [1]; a === a");
    assert!(same.as_bool().unwrap());
    assert!(!js_bool("[1] === [1]"));
}

// 7
#[test]
fn logical_short_circuit_avoids_right_side() {
    let value = run("let calls = 0; const inc = () => { calls += 1; return true; }; false && inc(); calls");
    assert_eq!(value.as_number(), Some(0.0));
    let value = run("let calls = 0; const inc = () => { calls += 1; return true; }; true || inc(); calls");
    assert_eq!(value.as_number(), Some(0.0));
    let value = run("let calls = 0; const inc = () => { calls += 1; return 7; }; true && inc()");
    assert_eq!(value.as_number(), Some(7.0));
    assert_eq!(text("0 || 'fallback'"), "fallback");
    assert_eq!(text("'first' && 'second'"), "second");
    assert!(run("null && x").is_null());
}

// 8
#[test]
fn nullish_coalescing() {
    assert_eq!(num("null ?? 5"), 5.0);
    assert_eq!(num("undefined ?? 5"), 5.0);
    assert_eq!(num("0 ?? 5"), 0.0);
    assert_eq!(text("'' ?? 'x'"), "");
    assert_eq!(text("false ?? 'x'"), "false");
}

// 9
#[test]
fn ternary_and_comma_operators() {
    assert_eq!(num("true ? 1 : 2"), 1.0);
    assert_eq!(num("false ? 1 : 2"), 2.0);
    assert_eq!(num("1 > 2 ? 10 : 3 > 2 ? 20 : 30"), 20.0);
    assert_eq!(num("(1, 2, 3)"), 3.0);
    let value = run("let a = 0; a = (a + 1, a + 2); a");
    assert_eq!(value.as_number(), Some(2.0));
}

// 10
#[test]
fn var_let_const_scoping() {
    assert_eq!(num("var x = 1; x"), 1.0);
    let value = run("let x = 1; { let x = 2; x = 3; } x");
    assert_eq!(value.as_number(), Some(1.0));
    let value = run("var x = 1; { var x = 5; } x");
    assert_eq!(value.as_number(), Some(5.0));
    let error = err("const x = 1; x = 2; x");
    assert!(matches!(error, JsError::Type(_)));
    assert!(error.to_string().contains("constant"));
}

// 11
#[test]
fn var_hoisting_and_function_hoisting() {
    assert!(run("var a; a").is_undefined());
    assert_eq!(num("function f() { x = 4; var x; return x; } f()"), 4.0);
    assert!(run("function g() { var y = x; var x = 4; return y; } g()").is_undefined());
    assert_eq!(num("add(2, 3); function add(a, b) { return a + b; }"), 5.0);
    let value = run("let r = f(); function f() { return 9; } r");
    assert_eq!(value.as_number(), Some(9.0));
    let value = run("if (true) { var hidden = 7; } hidden");
    assert_eq!(value.as_number(), Some(7.0));
}

// 12
#[test]
fn compound_assignment_and_update_operators() {
    let value = run("let a = 10; a += 5; a -= 3; a *= 2; a /= 4; a %= 5; a");
    // ((10+5-3)*2/4) = 6; 6 % 5 = 1
    assert_eq!(value.as_number(), Some(1.0));
    let value = run("let a = 'x'; a += 'y'; a");
    assert_eq!(value.as_str(), Some("xy"));
    let value = run("let i = 0; const a = i++; const b = ++i; i * 100 + a * 10 + b");
    // i: 0 -> 1 (a=0); then i=2 (b=2); 2*100 + 0 + 2 = 202
    assert_eq!(value.as_number(), Some(202.0));
    let value = run("const o = { n: 5 }; o.n++; o.n += 2; o.n");
    assert_eq!(value.as_number(), Some(8.0));
    let value = run("const a = [1, 2]; a[0] += 10; a[0]");
    assert_eq!(value.as_number(), Some(11.0));
}

// 13
#[test]
fn if_else_branches_and_truthiness() {
    let value = run("let r = ''; if (0) { r = 'a'; } else if ('') { r = 'b'; } else { r = 'c'; } r");
    assert_eq!(value.as_str(), Some("c"));
    let value = run("let r = 'no'; if ([]) { r = 'yes'; } r");
    assert_eq!(value.as_str(), Some("yes"));
}

// 14
#[test]
fn while_loop_break_and_continue() {
    let value = run("let i = 0; let sum = 0; while (i < 10) { i++; if (i === 3) continue; if (i === 6) break; sum += i; } sum");
    assert_eq!(value.as_number(), Some(1.0 + 2.0 + 4.0 + 5.0));
}

// 15
#[test]
fn do_while_runs_at_least_once() {
    let value = run("let n = 0; do { n++; } while (false); n");
    assert_eq!(value.as_number(), Some(1.0));
    let value = run("let i = 0; let sum = 0; do { sum += i; i++; } while (i < 4); sum");
    assert_eq!(value.as_number(), Some(6.0));
}

// 16
#[test]
fn for_loop_classic_forms() {
    assert_eq!(num("let s = 0; for (let i = 0; i < 5; i++) { s += i; } s"), 10.0);
    assert_eq!(num("let s = 0; for (let i = 0; i < 6; i++) { if (i === 2) continue; if (i === 5) break; s += i; } s"), 0.0 + 1.0 + 3.0 + 4.0);
    assert_eq!(num("let i = 0; for (;;) { i++; if (i >= 3) break; } i"), 3.0);
    assert_eq!(num("let s = 0; for (let i = 0; i < 3;) { s += 2; i++; } s"), 6.0);
    assert_eq!(num("let i = 0; for (; i < 2;) i++; i"), 2.0);
}

// 17
#[test]
fn recursive_functions_factorial_and_fibonacci() {
    assert_eq!(
        num("function fact(n) { return n <= 1 ? 1 : n * fact(n - 1); } fact(10)"),
        3628800.0
    );
    assert_eq!(
        num("function fib(n) { if (n < 2) return n; return fib(n - 1) + fib(n - 2); } fib(12)"),
        144.0
    );
}

// 18
#[test]
fn closures_capture_lexical_environment() {
    let value = run(
        "function makeCounter(start) { let count = start; return function() { count += 1; return count; }; } \
         const a = makeCounter(0); const b = makeCounter(10); a(); a(); b(); a();",
    );
    assert_eq!(value.as_number(), Some(3.0));
    let value = run(
        "function makeAdder(x) { return function(y) { return x + y; }; } \
         const add5 = makeAdder(5); add5(7)",
    );
    assert_eq!(value.as_number(), Some(12.0));
}

// 19
#[test]
fn closure_mutation_visible_to_outer_scope() {
    let value = run(
        "let total = 0; const add = (x) => { total += x; }; add(4); add(6); total",
    );
    assert_eq!(value.as_number(), Some(10.0));
}

// 20
#[test]
fn arrow_functions_concise_and_block_bodies() {
    assert_eq!(num("const double = x => x * 2; double(21)"), 42.0);
    assert_eq!(num("const add = (a, b) => a + b; add(3, 4)"), 7.0);
    assert_eq!(num("const zero = () => 0; zero()"), 0.0);
    assert_eq!(num("const f = x => { const y = x + 1; return y * 2; }; f(4)"), 10.0);
    assert_eq!(num("[1, 2, 3].map(x => x * x).reduce((a, b) => a + b, 0)"), 14.0);
    let value = run("const f = (a, b) => ({ sum: a + b }); f(1, 2).sum");
    assert_eq!(value.as_number(), Some(3.0));
}

// 21
#[test]
fn arrow_functions_inherit_lexical_this() {
    let value = run(
        "const obj = { value: 42, get: function() { const arrow = () => this.value; return arrow(); } }; obj.get()",
    );
    assert_eq!(value.as_number(), Some(42.0));
}

// 22
#[test]
fn this_in_object_and_method_calls() {
    let value = run(
        "const counter = { n: 1, inc: function(by) { this.n += by; return this.n; } }; counter.inc(4); counter.n",
    );
    assert_eq!(value.as_number(), Some(5.0));
    let value = run("const o = { a: 1, b: { c: 2, get: function() { return this.c; } } }; o.b.get()");
    assert_eq!(value.as_number(), Some(2.0));
}

// 23
#[test]
fn named_function_expression_and_arguments_object() {
    let value = run(
        "const fact = function inner(n) { return n <= 1 ? 1 : n * inner(n - 1); }; fact(5)",
    );
    assert_eq!(value.as_number(), Some(120.0));
    let value = run(
        "function sum() { let s = 0; for (let i = 0; i < arguments.length; i++) s += arguments[i]; return s; } sum(1, 2, 3, 4)",
    );
    assert_eq!(value.as_number(), Some(10.0));
    let value = run("function f(a, b) { return a + ':' + b; } f(1)");
    assert_eq!(value.as_str(), Some("1:undefined"));
    let value = run("(function(x) { return x * 3; })(7)");
    assert_eq!(value.as_number(), Some(21.0));
}

// 24
#[test]
fn array_literals_indexing_and_length_mutation() {
    let value = run("const a = [1, 2, 3]; a[1] = 20; a[1] + a[2] + a.length");
    assert_eq!(value.as_number(), Some(26.0));
    let value = run("const a = [1, 2]; a[5] = 9; a.length * 10 + a[5]");
    assert_eq!(value.as_number(), Some(69.0));
    assert!(run("const a = [1, 2]; a[5] = 9; a[4]").is_undefined());
    let value = run("const a = [1, 2, 3]; a.length = 1; a.length");
    assert_eq!(value.as_number(), Some(1.0));
    let value = run("const a = []; a[0] = 'x'; a[1] = 2; a.join('-')");
    assert_eq!(value.as_str(), Some("x-2"));
}

// 25
#[test]
fn array_push_pop_shift_unshift() {
    let value = run("const a = [1]; a.push(2, 3); a.pop(); a.unshift(0); a.shift(); a.join(',')");
    assert_eq!(value.as_str(), Some("1,2"));
    let value = run("const a = []; const r = a.pop(); r === undefined && a.length === 0");
    assert!(value.as_bool().unwrap());
    let value = run("const a = [1, 2]; a.push(3); a.length");
    assert_eq!(value.as_number(), Some(3.0));
}

// 26
#[test]
fn array_join_slice_index_of_and_includes() {
    assert_eq!(text("[1, null, undefined, 4].join('-')"), "1---4");
    assert_eq!(text("['a', 'b'].join()"), "a,b");
    let value = run("[1, 2, 3, 4, 5].slice(1, -1).join(',')");
    assert_eq!(value.as_str(), Some("2,3,4"));
    assert_eq!(num("[1, 2, 3, 2].indexOf(2)"), 1.0);
    assert_eq!(num("[1, 2, 3, 2].indexOf(2, 2)"), 3.0);
    assert_eq!(num("[1, 2].indexOf(9)"), -1.0);
    assert!(js_bool("[1, 2, 3].includes(2)"));
    assert!(!js_bool("[1, 2, 3].includes('2')"));
    assert!(js_bool("[1, 2, 3].includes(3)"));
}

// 27
#[test]
fn array_map_filter_and_reduce() {
    let value = run("[1, 2, 3, 4].map((x, i) => x * 10 + i).join(',')");
    assert_eq!(value.as_str(), Some("10,21,32,43"));
    let value = run("[1, 2, 3, 4, 5].filter(x => x % 2 === 1).join(',')");
    assert_eq!(value.as_str(), Some("1,3,5"));
    assert_eq!(num("[1, 2, 3, 4].reduce((acc, x) => acc + x, 10)"), 20.0);
    assert_eq!(num("[5, 6, 7].reduce((acc, x) => acc * x)"), 210.0);
    let error = err("[].reduce((a, b) => a + b)");
    assert!(matches!(error, JsError::Type(_)));
}

// 28
#[test]
fn array_for_each_some_every_reverse_and_concat() {
    let value = run("let s = 0; [1, 2, 3].forEach(x => { s += x; }); s");
    assert_eq!(value.as_number(), Some(6.0));
    assert!(js_bool("[1, 2, 3].some(x => x > 2)"));
    assert!(!js_bool("[1, 2, 3].some(x => x > 5)"));
    assert!(js_bool("[2, 4].every(x => x % 2 === 0)"));
    assert!(!js_bool("[2, 3].every(x => x % 2 === 0)"));
    let value = run("const a = [1, 2, 3]; a.reverse(); a.join(',')");
    assert_eq!(value.as_str(), Some("3,2,1"));
    let value = run("[1].concat([2, 3], 4).join(',')");
    assert_eq!(value.as_str(), Some("1,2,3,4"));
}

// 29
#[test]
fn array_constructor_and_is_array() {
    assert!(js_bool("Array.isArray([])"));
    assert!(js_bool("Array.isArray(Array(3))"));
    assert!(!js_bool("Array.isArray('abc')"));
    assert!(!js_bool("Array.isArray({})"));
    assert_eq!(num("Array(4).length"), 4.0);
    assert!(run("Array(2)[0]").is_undefined());
    assert_eq!(text("Array(1, 'a').join('-')"), "1-a");
}

// 30
#[test]
fn object_literals_properties_shorthand_and_mutation() {
    let value = run("const o = { a: 1, 'b c': 2, nested: { x: 3 } }; o.nested.x = 10; o.a + o['b c'] + o.nested.x");
    assert_eq!(value.as_number(), Some(13.0));
    let value = run("const x = 5; const y = 6; const o = { x, y }; o.x * o.y");
    assert_eq!(value.as_number(), Some(30.0));
    let value = run("const o = { x: 1, x: 2 }; o.x");
    assert_eq!(value.as_number(), Some(2.0));
    assert!(run("const o = {}; o.missing").is_undefined());
}

// 31
#[test]
fn object_keys_and_has_own_property() {
    let value = run("Object.keys({ a: 1, b: 2, c: 3 }).join(',')");
    assert_eq!(value.as_str(), Some("a,b,c"));
    let value = run("Object.keys([10, 20]).join(',')");
    assert_eq!(value.as_str(), Some("0,1"));
    assert!(js_bool("({ a: 1 }).hasOwnProperty('a')"));
    assert!(!js_bool("({ a: 1 }).hasOwnProperty('b')"));
    assert!(js_bool("[5].hasOwnProperty('0')"));
    assert!(js_bool("[5].hasOwnProperty('length')"));
}

// 32
#[test]
fn object_methods_with_mutable_state() {
    let value = run(
        "const stack = { items: [], push: function(v) { this.items.push(v); return this; } }; \
         stack.push(1).push(2); stack.items.join(',')",
    );
    assert_eq!(value.as_str(), Some("1,2"));
}

// 33
#[test]
fn string_length_and_unicode_char_access() {
    assert_eq!(num("'hello'.length"), 5.0);
    assert_eq!(text("'café'.charAt(3)"), "é");
    assert_eq!(text("'café'.charAt(9)"), "");
    assert_eq!(num("'A'.charCodeAt(0)"), 65.0);
    assert!(num("'é'.charCodeAt(0)").is_nan() || num("'é'.charCodeAt(0)") == 233.0);
    assert!(num("'x'.charCodeAt(5)").is_nan());
    assert_eq!(num("'😀x'.length"), 2.0);
}

// 34
#[test]
fn string_slice_and_substring() {
    assert_eq!(text("'abcdef'.slice(1, 4)"), "bcd");
    assert_eq!(text("'abcdef'.slice(-3)"), "def");
    assert_eq!(text("'abcdef'.slice(4, 2)"), "");
    assert_eq!(text("'abcdef'.substring(4, 2)"), "cd");
    assert_eq!(text("'abcdef'.substring(-2, 2)"), "ab");
    assert_eq!(text("'café'.slice(1, 3)"), "af");
}

// 35
#[test]
fn string_search_methods() {
    assert_eq!(num("'banana'.indexOf('na')"), 2.0);
    assert_eq!(num("'banana'.indexOf('na', 3)"), 4.0);
    assert_eq!(num("'banana'.indexOf('zz')"), -1.0);
    assert_eq!(num("'café'.indexOf('é')"), 3.0);
    assert!(js_bool("'hello'.includes('ell')"));
    assert!(!js_bool("'hello'.includes('xyz')"));
    assert!(js_bool("'hello'.startsWith('he')"));
    assert!(js_bool("'hello'.startsWith('el', 1)"));
    assert!(js_bool("'hello'.endsWith('lo')"));
    assert!(js_bool("'hello'.endsWith('ell', 4)"));
    assert!(!js_bool("'hello'.endsWith('he')"));
}

// 36
#[test]
fn string_transform_methods() {
    assert_eq!(text("'Hello'.toUpperCase()"), "HELLO");
    assert_eq!(text("'HeLLo'.toLowerCase()"), "hello");
    assert_eq!(text("'  padded \\n'.trim()"), "padded");
    assert_eq!(text("'a,b,c'.split(',').join('|')"), "a|b|c");
    assert_eq!(text("'abc'.split('').join('-')"), "a-b-c");
    assert_eq!(text("'ab'.repeat(3)"), "ababab");
    assert_eq!(text("'ab'.repeat(0)"), "");
    assert_eq!(text("'banana'.replace('na', 'NA')"), "baNAna");
    assert_eq!(text("'café'.toUpperCase()"), "CAFÉ");
}

// 37
#[test]
fn constructor_conversions() {
    assert_eq!(num("Number('42')"), 42.0);
    assert_eq!(num("Number('')"), 0.0);
    assert_eq!(num("Number(true)"), 1.0);
    assert_eq!(num("Number()"), 0.0);
    assert!(num("Number('abc')").is_nan());
    assert_eq!(text("String(123)"), "123");
    assert_eq!(text("String(null)"), "null");
    assert_eq!(text("String()"), "");
    assert_eq!(text("Boolean(1)"), "true");
    assert_eq!(text("Boolean('')"), "false");
    assert_eq!(text("Boolean({})"), "true");
}

// 38
#[test]
fn parse_int_parse_float_is_nan_and_is_finite() {
    assert_eq!(num("parseInt('42px')"), 42.0);
    assert_eq!(num("parseInt('  -17')"), -17.0);
    assert_eq!(num("parseInt('ff', 16)"), 255.0);
    assert_eq!(num("parseInt('0x1f')"), 31.0);
    assert_eq!(num("parseInt('101', 2)"), 5.0);
    assert!(num("parseInt('abc')").is_nan());
    assert_eq!(num("parseFloat('3.14abc')"), 3.14);
    assert_eq!(num("parseFloat('  2.5e2')"), 250.0);
    assert!(num("parseFloat('abc')").is_nan());
    assert!(js_bool("isNaN('abc')"));
    assert!(!js_bool("isNaN('42')"));
    assert!(js_bool("isFinite('42')"));
    assert!(!js_bool("isFinite(Infinity)"));
    assert!(!js_bool("isFinite(NaN)"));
}

// 39
#[test]
fn math_builtins() {
    assert_eq!(num("Math.abs(-7)"), 7.0);
    assert_eq!(num("Math.floor(2.9)"), 2.0);
    assert_eq!(num("Math.floor(-2.1)"), -3.0);
    assert_eq!(num("Math.ceil(2.1)"), 3.0);
    assert_eq!(num("Math.round(2.5)"), 3.0);
    assert_eq!(num("Math.trunc(-2.9)"), -2.0);
    assert_eq!(num("Math.sqrt(81)"), 9.0);
    assert_eq!(num("Math.pow(2, 10)"), 1024.0);
    assert_eq!(num("Math.min(3, 1, 2)"), 1.0);
    assert_eq!(num("Math.max(3, 1, 2)"), 3.0);
    assert_eq!(num("Math.sign(-5)"), -1.0);
    assert_eq!(num("Math.sign(0)"), 0.0);
    assert!((num("Math.PI") - std::f64::consts::PI).abs() < 1e-12);
    assert!(num("Math.min()") == f64::INFINITY);
    assert!(num("Math.max()") == f64::NEG_INFINITY);
}

// 40
#[test]
fn print_and_console_forward_to_host() {
    let (_, lines) = run_host("print('hello', 1 + 1); console.log('a', [1, 2]); console.info('info'); console.warn('careful'); console.error('bad'); console.debug('dbg');");
    assert_eq!(
        lines,
        vec![
            "hello 2".to_string(),
            "a 1,2".to_string(),
            "info".to_string(),
            "warn: careful".to_string(),
            "error: bad".to_string(),
            "dbg".to_string(),
        ]
    );
}

// 41
#[test]
fn throw_try_catch_and_error_properties() {
    let value = run("let msg = ''; try { throw 'boom'; } catch (e) { msg = e; } msg");
    assert_eq!(value.as_str(), Some("boom"));
    let value = run(
        "let out = ''; try { throw new Error('bad'); } catch (e) { out = e.name + ':' + e.message + ':' + String(e); } out",
    );
    assert_eq!(value.as_str(), Some("Error:bad:Error: bad"));
    let value = run("const e = new TypeError('oops'); e.name + ':' + e.message");
    assert_eq!(value.as_str(), Some("TypeError:oops"));
}

// 42
#[test]
fn catch_handles_runtime_errors_and_finally_runs() {
    let value = run("let out = 'none'; try { null.x; } catch (e) { out = e.name; } out");
    assert_eq!(value.as_str(), Some("TypeError"));
    let value = run("let log = ''; try { log += 't'; throw 1; } catch (e) { log += 'c'; } finally { log += 'f'; } log");
    assert_eq!(value.as_str(), Some("tcf"));
    let value = run("let log = ''; try { log += 't'; } finally { log += 'f'; } log");
    assert_eq!(value.as_str(), Some("tf"));
    let value = run("let x = 0; function f() { try { return 1; } finally { x = 1; } } const r = f(); r * 10 + x");
    assert_eq!(value.as_number(), Some(11.0));
}

// 43
#[test]
fn finally_overrides_return_in_function() {
    let value = run(
        "function f() { try { return 1; } finally { return 2; } } f()",
    );
    assert_eq!(value.as_number(), Some(2.0));
    let value = run(
        "function f() { try { throw 'e'; } finally { return 3; } } f()",
    );
    assert_eq!(value.as_number(), Some(3.0));
    let value = run(
        "let ran = false; function f() { try { try { throw 'x'; } finally { ran = true; } } catch (e) { return e + ':' + ran; } } f()",
    );
    assert_eq!(value.as_str(), Some("x:true"));
}

// 44
#[test]
fn uncaught_throw_is_reported_and_step_limit_guards_loops() {
    let error = err("throw new RangeError('nope')");
    match error {
        JsError::Exception(value) => assert_eq!(value.to_js_string(), "RangeError: nope"),
        other => panic!("unexpected error: {other}"),
    }
    let limits = JsLimits {
        max_steps: 5_000,
        ..JsLimits::default()
    };
    let error = run_limits("while (true) {}", limits).expect_err("infinite loop must stop");
    assert!(matches!(error, JsError::StepLimit { limit: 5_000 }));
    assert!(error.to_string().contains("step limit"));
}

// 45
#[test]
fn depth_limit_guards_infinite_recursion() {
    let limits = JsLimits {
        max_depth: 16,
        ..JsLimits::default()
    };
    let error = run_limits("function f() { return f(); } f();", limits)
        .expect_err("recursion must stop");
    assert!(matches!(error, JsError::DepthLimit { limit: 16 }));
    assert_eq!(
        num("function f(n) { return n === 0 ? 0 : 1 + f(n - 1); } f(20)"),
        20.0
    );
}

// 46
#[test]
fn source_size_and_string_and_array_limits() {
    let limits = JsLimits {
        max_source_bytes: 8,
        ..JsLimits::default()
    };
    let error = run_limits("let x = 12345;", limits).expect_err("source too large");
    assert!(matches!(error, JsError::SourceTooLarge { limit: 8, .. }));

    let limits = JsLimits {
        max_string_bytes: 32,
        ..JsLimits::default()
    };
    let error = run_limits("'abcdefgh'.repeat(100)", limits).expect_err("string too large");
    assert!(matches!(error, JsError::Range(_)));

    let limits = JsLimits {
        max_array_length: 10,
        ..JsLimits::default()
    };
    let error = run_limits("const a = []; a.length = 100;", limits).expect_err("array too large");
    assert!(matches!(error, JsError::Range(_)));
    let error = run_limits("Array(100)", limits).expect_err("array constructor too large");
    assert!(matches!(error, JsError::Range(_)));
}

// 47
#[test]
fn syntax_errors_are_reported_with_line_numbers() {
    let error = err("let x = ;");
    match error {
        JsError::Syntax { line, .. } => assert_eq!(line, 1),
        other => panic!("unexpected error: {other}"),
    }
    let error = err("let a = 1;\nlet b = (2 + ;");
    match error {
        JsError::Syntax { line, .. } => assert_eq!(line, 2),
        other => panic!("unexpected error: {other}"),
    }
    assert!(matches!(err("if (true) {"), JsError::Syntax { .. }));
    assert!(matches!(err("'unterminated"), JsError::Syntax { .. }));
    assert!(matches!(err("/* open comment"), JsError::Syntax { .. }));
    assert!(matches!(err("const x;"), JsError::Syntax { .. }));
    assert!(matches!(err("1 = 2;"), JsError::Syntax { .. }));
    assert!(matches!(err("return 1;"), JsError::Syntax { .. }));
    assert!(matches!(err("break;"), JsError::Syntax { .. }));
    assert!(matches!(err("continue;"), JsError::Syntax { .. }));
    assert!(matches!(err("throw\n1;"), JsError::Syntax { .. }));
    assert!(matches!(err("let x = `template`;"), JsError::Syntax { .. }));
    assert!(matches!(err("try { 1; }"), JsError::Syntax { .. }));
    assert!(matches!(err("1 +"), JsError::Syntax { .. }));
    assert!(matches!(err("[1,,2];"), JsError::Syntax { .. }));
    assert!(matches!(err("0x;"), JsError::Syntax { .. }));
    assert!(matches!(err("1e;"), JsError::Syntax { .. }));
    assert!(matches!(err("1abc;"), JsError::Syntax { .. }));
    assert!(matches!(err("@"), JsError::Syntax { .. }));
    assert!(matches!(err("let x = 1 let y = 2;"), JsError::Syntax { .. }));
}

// 48
#[test]
fn parser_depth_limit_prevents_stack_overflow() {
    let deep = format!("{}1{}", "(".repeat(400), ")".repeat(400));
    let error = err(&deep);
    assert!(matches!(error, JsError::Syntax { .. }));
    assert!(error.to_string().contains("depth"));
}

// 49
#[test]
fn new_expression_constructs_objects_and_errors() {
    let value = run(
        "function Point(x, y) { this.x = x; this.y = y; } const p = new Point(3, 4); p.x * p.y",
    );
    assert_eq!(value.as_number(), Some(12.0));
    let value = run(
        "function Box() { return { custom: true }; } new Box().custom",
    );
    assert!(value.as_bool().unwrap_or(false));
    let value = run(
        "function Empty() { this.a = 1; return 7; } new Empty().a",
    );
    assert_eq!(value.as_number(), Some(1.0));
    let value = run("new Error('oops').message");
    assert_eq!(value.as_str(), Some("oops"));
    assert!(matches!(err("new 5();"), JsError::Type(_)));
}

// 50
#[test]
fn number_to_string_formatting_and_methods() {
    assert_eq!(text("String(1.5)"), "1.5");
    assert_eq!(text("String(-0)"), "0");
    assert_eq!(text("String(1e21)"), "1e+21");
    assert_eq!(text("String(0.0000001)"), "1e-7");
    assert_eq!(text("String(NaN)"), "NaN");
    assert_eq!(text("String(Infinity)"), "Infinity");
    assert_eq!(text("String(-Infinity)"), "-Infinity");
    assert_eq!(text("(255).toString(16)"), "ff");
    assert_eq!(text("(10).toString(2)"), "1010");
    assert_eq!(text("(3.14159).toFixed(2)"), "3.14");
    let error = err("(1).toString(1)");
    assert!(matches!(error, JsError::Range(_)));
}

// 51
#[test]
fn value_string_conversion_rules() {
    assert_eq!(text("[1, [2, 3]]"), "1,2,3");
    assert_eq!(text("({})"), "[object Object]");
    assert_eq!(text("String(function f() {})"), "function f() { [code] }");
    assert_eq!(text("String(Math.abs)"), "function abs() { [native code] }");
    assert_eq!(text("'a' + 1 + 2"), "a12");
    assert_eq!(text("1 + 2 + 'a'"), "3a");
    assert_eq!(text("[] + {}"), "[object Object]");
    assert_eq!(text("null + 1"), "1");
    assert_eq!(text("undefined + 1"), "NaN");
    assert_eq!(text("[1, 2] + [3]"), "1,23");
}

// 52
#[test]
fn typeof_and_reference_errors() {
    assert_eq!(text("typeof NaN"), "number");
    assert_eq!(text("typeof print"), "function");
    let error = err("notDefined + 1");
    assert!(matches!(error, JsError::Reference(_)));
    assert!(error.to_string().contains("notDefined"));
    let error = err("notDefined()");
    assert!(matches!(error, JsError::Reference(_)));
    let error = err("const x = 1; x()");
    assert!(matches!(error, JsError::Type(_)));
    let error = err("null.length");
    assert!(matches!(error, JsError::Type(_)));
    let error = err("undefined.x = 1");
    assert!(matches!(error, JsError::Type(_)));
}

// 53
#[test]
fn comments_newlines_and_automatic_semicolons() {
    assert_eq!(
        num("// line comment\nlet a = 1 /* block\ncomment */ + 2\nlet b = 3\nreturnValue = a * b\nreturnValue"),
        9.0
    );
    let value = run("function f() {\n  return\n  42\n}\nf()");
    assert!(value.is_undefined(), "newline after return ends the statement");
    let value = run("let a = 1\nlet b = 2\na + b");
    assert_eq!(value.as_number(), Some(3.0));
    let value = run("let a = 1; a\n++a\n");
    assert_eq!(value.as_number(), Some(2.0), "prefix ++ starts a new statement");
    let value = run("function f() { let a = 1; let b = a\n++a; return b * 10 + a; } f()");
    assert_eq!(value.as_number(), Some(12.0), "newline ends the first statement");
}

// 54
#[test]
fn empty_program_and_statement_completion_values() {
    assert!(run("").is_undefined());
    assert!(run("  // only a comment\n").is_undefined());
    assert!(run("let x = 1;").is_undefined());
    assert_eq!(num("1; 2; 3;"), 3.0);
    assert_eq!(num("let x = 4; x;"), 4.0);
}

// 55
#[test]
fn realistic_program_combining_features() {
    let source = r#"
        function range(n) {
            const out = [];
            for (let i = 0; i < n; i++) out.push(i);
            return out;
        }
        const describe = (label, values) => {
            const total = values.reduce((a, b) => a + b, 0);
            const evens = values.filter(x => x % 2 === 0);
            return label + ': count=' + values.length + ' sum=' + total + ' evens=' + evens.join('/');
        };
        const text = describe('nums', range(6));
        print(text);
        const obj = { text, length: text.length };
        obj.text;
    "#;
    let (value, lines) = run_host(source);
    assert_eq!(lines, vec!["nums: count=6 sum=15 evens=0/2/4".to_string()]);
    assert_eq!(
        value.as_str(),
        Some("nums: count=6 sum=15 evens=0/2/4")
    );
}

// 56
#[test]
fn evaluation_is_deterministic() {
    let source = "let s = 0; for (let i = 0; i < 50; i++) { s += (i * 3) % 7; } s";
    let first = num(source);
    let second = num(source);
    assert_eq!(first, second);
    let values: Vec<String> = (0..5).map(|_| text("[1, 2, 3].map(x => x * 2).join('-')")).collect();
    assert!(values.iter().all(|v| v == "2-4-6"));
}

// 57
#[test]
fn value_inspection_helpers() {
    assert!(Value::undefined().is_undefined());
    assert!(Value::undefined().is_nullish());
    assert!(Value::null().is_null());
    assert!(Value::null().is_nullish());
    assert!(Value::null().type_of() == "object");
    assert_eq!(Value::bool(true).as_bool(), Some(true));
    assert_eq!(Value::number(2.5).as_number(), Some(2.5));
    assert_eq!(Value::string("hi").as_str(), Some("hi"));
    assert!(Value::string("f").as_number().is_none());
    assert!(!Value::number(0.0).is_truthy());
    assert!(Value::number(f64::NAN).is_truthy() == false);
    assert!(Value::string("x").is_truthy());
    assert!(!Value::null().is_function());
    assert_eq!(Value::number(42.0).to_js_string(), "42");
    assert_eq!(format!("{}", Value::bool(false)), "false");
}

// 58
#[test]
fn function_equality_and_identity() {
    assert!(js_bool("const f = function() {}; f === f"));
    assert!(!js_bool("(function() {}) === (function() {})"));
    assert!(js_bool("const o = {}; o === o"));
    assert!(js_bool("Math.abs === Math.abs"));
    assert!(!js_bool("Math.abs === Math.floor"));
}

// 59
#[test]
fn object_and_array_to_string_and_methods_on_primitives() {
    assert_eq!(text("String({ a: 1 })"), "[object Object]");
    assert_eq!(text("[1, 2, 3].toString()"), "1,2,3");
    assert_eq!(text("({ toString: function() { return 'custom'; } }).toString()"), "custom");
    assert!(js_bool("true.toString() === 'true'"));
    assert_eq!(text("(123).toString()"), "123");
}

// 60
#[test]
fn try_catch_scope_and_nested_catches() {
    let value = run(
        "let out = ''; try { throw new TypeError('first'); } catch (e) { out += e.name; try { throw 'second'; } catch (inner) { out += '+' + inner; } } out",
    );
    assert_eq!(value.as_str(), Some("TypeError+second"));
    let value = run(
        "let e = 'outer'; try { throw 'inner'; } catch (e) { e = 'changed'; } e",
    );
    assert_eq!(value.as_str(), Some("outer"));
}

// 61
#[test]
fn loop_control_inside_nested_functions() {
    let value = run(
        "let sum = 0; for (let i = 0; i < 4; i++) { const f = () => i * 2; sum += f(); } sum",
    );
    assert_eq!(value.as_number(), Some(12.0));
    let value = run(
        "let found = 0; while (true) { found += 1; if (found === 3) break; } found",
    );
    assert_eq!(value.as_number(), Some(3.0));
}

// 62
#[test]
fn string_escapes_and_identifiers() {
    assert_eq!(num("'a\\nb'.length"), 3.0);
    assert_eq!(text("'\\u0041\\u{1F600}'.charAt(0)"), "A");
    assert_eq!(text("'\\x41\\t'"), "A\t");
    assert_eq!(num("let $x = 2; let _y = 3; $x * _y"), 6.0);
    assert_eq!(text("'it\\'s'"), "it's");
    assert_eq!(text("\"quote\\\"\""), "quote\"");
}

// 63
#[test]
fn error_display_and_trait_objects() {
    let error = err("throw new Error('x')");
    assert!(error.to_string().contains("Uncaught exception: Error: x"));
    let _: &dyn std::error::Error = &error;
    let syntax = err("let = 1;");
    assert!(syntax.to_string().starts_with("SyntaxError at line 1"));
    let reference = err("missing;");
    assert!(reference.to_string().starts_with("ReferenceError:"));
    let type_error = err("(1)()");
    assert!(type_error.to_string().starts_with("TypeError:"));
}

// 64
#[test]
fn assignment_to_undeclared_name_creates_global() {
    let value = run("function setIt() { leak = 7; } setIt(); leak");
    assert_eq!(value.as_number(), Some(7.0));
}

// 65
#[test]
fn nested_arrays_objects_and_json_like_traversal() {
    let value = run(
        "const data = { items: [{ name: 'a', qty: 2 }, { name: 'b', qty: 3 }] }; \
         let total = 0; for (let i = 0; i < data.items.length; i++) { total += data.items[i].qty; } \
         data.items.map(it => it.name).join('+') + '=' + total",
    );
    assert_eq!(value.as_str(), Some("a+b=5"));
}

// 66
#[test]
fn host_null_and_limits_defaults_are_stable() {
    let mut host = NullHost;
    host.log("ignored");
    let limits = JsLimits::default();
    assert_eq!(limits.max_source_bytes, 1024 * 1024);
    assert_eq!(limits.max_steps, 200_000);
    assert_eq!(limits.max_depth, 64);
    assert_eq!(limits.max_string_bytes, 4 * 1024 * 1024);
    assert_eq!(limits.max_array_length, 1_000_000);
    assert_eq!(eval_with_limits("6 * 7", &limits).unwrap().as_number(), Some(42.0));
}

// ---------------------------------------------------------------------------
// DOM bridge tests
// ---------------------------------------------------------------------------

use std::collections::HashMap;

struct FakeElement {
    text: String,
    attrs: HashMap<String, String>,
}

struct DomHost {
    lines: Vec<String>,
    ids: HashMap<String, u64>,
    elements: HashMap<u64, FakeElement>,
    title: String,
    next_handle: u64,
    children: HashMap<u64, Vec<u64>>,
    parents: HashMap<u64, u64>,
    created_tags: Vec<String>,
}

impl DomHost {
    fn new() -> Self {
        Self {
            lines: Vec::new(),
            ids: HashMap::new(),
            elements: HashMap::new(),
            title: String::new(),
            next_handle: 100,
            children: HashMap::new(),
            parents: HashMap::new(),
            created_tags: Vec::new(),
        }
    }

    fn add_element(&mut self, handle: u64, id: &str, text: &str) {
        let mut attrs = HashMap::new();
        attrs.insert("id".to_string(), id.to_string());
        self.ids.insert(id.to_string(), handle);
        self.elements.insert(
            handle,
            FakeElement {
                text: text.to_string(),
                attrs,
            },
        );
        self.children.entry(handle).or_default();
    }
}

impl Host for DomHost {
    fn log(&mut self, message: &str) {
        self.lines.push(message.to_string());
    }

    fn document_get_element_by_id(&mut self, id: &str) -> Option<ElementId> {
        self.ids.get(id).copied().map(ElementId)
    }

    fn element_get_text(&mut self, element: ElementId) -> Option<String> {
        self.elements.get(&element.0).map(|el| el.text.clone())
    }

    fn element_set_text(&mut self, element: ElementId, text: &str) -> bool {
        match self.elements.get_mut(&element.0) {
            Some(el) => {
                el.text = text.to_string();
                true
            }
            None => false,
        }
    }

    fn element_get_attribute(&mut self, element: ElementId, name: &str) -> Option<String> {
        self.elements
            .get(&element.0)
            .and_then(|el| el.attrs.get(name).cloned())
    }

    fn element_set_attribute(&mut self, element: ElementId, name: &str, value: &str) -> bool {
        match self.elements.get_mut(&element.0) {
            Some(el) => {
                if name == "id" {
                    if let Some(old) = el.attrs.get("id") {
                        self.ids.remove(old);
                    }
                    self.ids.insert(value.to_string(), element.0);
                }
                el.attrs.insert(name.to_string(), value.to_string());
                true
            }
            None => false,
        }
    }

    fn document_get_title(&mut self) -> Option<String> {
        Some(self.title.clone())
    }

    fn document_set_title(&mut self, title: &str) -> bool {
        if title.len() > 64 {
            return false;
        }
        self.title = title.to_string();
        true
    }

    fn document_create_element(&mut self, tag: &str) -> Option<ElementId> {
        if tag == "reject" || tag.is_empty() {
            return None;
        }
        self.created_tags.push(tag.to_string());
        let handle = self.next_handle;
        self.next_handle += 1;
        self.elements.insert(
            handle,
            FakeElement {
                text: String::new(),
                attrs: HashMap::new(),
            },
        );
        self.children.insert(handle, Vec::new());
        Some(ElementId(handle))
    }

    fn element_append_child(&mut self, parent: ElementId, child: ElementId) -> bool {
        if !self.elements.contains_key(&parent.0) || !self.elements.contains_key(&child.0) {
            return false;
        }
        let mut current = Some(parent.0);
        while let Some(id) = current {
            if id == child.0 {
                return false;
            }
            current = self.parents.get(&id).copied();
        }
        if let Some(old_parent) = self.parents.remove(&child.0) {
            if let Some(list) = self.children.get_mut(&old_parent) {
                list.retain(|candidate| *candidate != child.0);
            }
        }
        self.children.entry(parent.0).or_default().push(child.0);
        self.parents.insert(child.0, parent.0);
        true
    }

    fn element_remove_child(&mut self, parent: ElementId, child: ElementId) -> bool {
        if self.parents.get(&child.0) != Some(&parent.0) {
            return false;
        }
        let removed = match self.children.get_mut(&parent.0) {
            Some(list) => match list.iter().position(|candidate| *candidate == child.0) {
                Some(position) => {
                    list.remove(position);
                    true
                }
                None => false,
            },
            None => false,
        };
        if removed {
            self.parents.remove(&child.0);
        }
        removed
    }
}

fn eval_dom(host: &mut DomHost, source: &str) -> Result<Value, JsError> {
    eval_with_host(source, &JsLimits::default(), host)
}

// 67
#[test]
fn document_get_element_by_id_text_content_roundtrip() {
    let mut host = DomHost::new();
    host.add_element(7, "out", "before");

    let value = eval_dom(
        &mut host,
        "document.getElementById('out').textContent = 'AFTER'; document.getElementById('out').textContent",
    )
    .expect("dom script ok");
    assert_eq!(value.as_str(), Some("AFTER"));
    assert_eq!(host.elements.get(&7).expect("element").text, "AFTER");

    let value = eval_dom(
        &mut host,
        "const el = document.getElementById('out'); el.innerText = 'via-inner'; el.textContent",
    )
    .expect("innerText alias ok");
    assert_eq!(value.as_str(), Some("via-inner"));
    assert_eq!(
        eval_dom(
            &mut host,
            "document.getElementById('out') === document.getElementById('out')"
        )
        .expect("identity ok")
        .as_bool(),
        Some(true)
    );
    assert_eq!(
        eval_dom(&mut host, "typeof document === 'object' && typeof document.getElementById === 'function'")
            .expect("document shape")
            .as_bool(),
        Some(true)
    );
}

// 68
#[test]
fn unknown_element_returns_null_and_errors_on_property_access() {
    let mut host = DomHost::new();
    host.add_element(1, "known", "text");

    let missing = eval_dom(&mut host, "document.getElementById('missing')").expect("lookup ok");
    assert!(missing.is_null());
    let eq_null = eval_dom(
        &mut host,
        "document.getElementById('missing') === null",
    )
    .expect("comparison ok");
    assert_eq!(eq_null.as_bool(), Some(true));

    match eval_dom(
        &mut host,
        "document.getElementById('missing').textContent = 'x'",
    ) {
        Err(JsError::Type(message)) => assert!(message.contains("Cannot set properties of null")),
        other => panic!("expected TypeError, got {other:?}"),
    }

    // A Host with no DOM overrides reports unsupported lookups as null.
    let mut capture = CaptureHost { lines: Vec::new() };
    let value = eval_with_host(
        "document.getElementById('anything')",
        &JsLimits::default(),
        &mut capture,
    )
    .expect("default host lookup ok");
    assert!(value.is_null());
}

// 69
#[test]
fn attribute_get_set_and_id_class_properties() {
    let mut host = DomHost::new();
    host.add_element(3, "out", "body");

    let value = eval_dom(
        &mut host,
        "const el = document.getElementById('out'); \
         el.id = 'renamed'; \
         el.className = 'big active'; \
         el.setAttribute('DATA-K', 'v1'); \
         el.getAttribute('data-k')",
    )
    .expect("attribute script ok");
    assert_eq!(value.as_str(), Some("v1"));

    let el = host.elements.get(&3).expect("element");
    assert_eq!(el.attrs.get("id").map(String::as_str), Some("renamed"));
    assert_eq!(
        el.attrs.get("class").map(String::as_str),
        Some("big active")
    );
    assert_eq!(el.attrs.get("data-k").map(String::as_str), Some("v1"));

    let value = eval_dom(
        &mut host,
        "const el = document.getElementById('renamed'); \
         el.id + '|' + el.className + '|' + (el.getAttribute('missing') === null) + '|' + el.getAttribute('id')",
    )
    .expect("property reads ok");
    assert_eq!(value.as_str(), Some("renamed|big active|true|renamed"));

    let value = eval_dom(
        &mut host,
        "const el = document.getElementById('renamed'); el.id = 123; el.id",
    )
    .expect("numeric attribute value ok");
    assert_eq!(value.as_str(), Some("123"));
}

// 70
#[test]
fn dom_scripts_still_enforce_step_and_string_limits() {
    let mut host = DomHost::new();
    host.add_element(1, "out", "start");

    let limits = JsLimits {
        max_steps: 500,
        ..JsLimits::default()
    };
    let error = eval_with_host(
        "const el = document.getElementById('out'); while (true) { el.textContent = 'loop'; }",
        &limits,
        &mut host,
    )
    .expect_err("infinite loop must hit step limit");
    match error {
        JsError::StepLimit { limit } => assert_eq!(limit, 500),
        other => panic!("expected StepLimit, got {other:?}"),
    }

    host.elements.get_mut(&1).expect("element").text = "too-long".to_string();
    let string_limits = JsLimits {
        max_string_bytes: 4,
        ..JsLimits::default()
    };
    let error = eval_with_host(
        "document.getElementById('out').textContent",
        &string_limits,
        &mut host,
    )
    .expect_err("host text above max_string_bytes must be rejected");
    match error {
        JsError::Range(message) => assert!(message.contains("exceeds limit")),
        other => panic!("expected Range error, got {other:?}"),
    }

    let error = eval_with_host(
        "document.getElementById('out').textContent = 'toolong'",
        &string_limits,
        &mut host,
    )
    .expect_err("written text above max_string_bytes must be rejected");
    assert!(matches!(error, JsError::Range(_)), "got {error:?}");
}

// 71
#[test]
fn eval_with_host_report_counts_steps() {
    let mut host = CaptureHost { lines: Vec::new() };
    let report = eval_with_host_report(
        "let total = 0; for (let i = 0; i < 3; i++) { total += i; } total",
        &JsLimits::default(),
        &mut host,
    )
    .expect("report ok");
    assert_eq!(report.value.as_number(), Some(3.0));
    assert!(report.steps > 0);
    assert!(report.steps <= JsLimits::default().max_steps);

    let empty = eval_with_host_report("", &JsLimits::default(), &mut host).expect("empty ok");
    assert!(empty.value.is_undefined());
    assert_eq!(empty.steps, 0);
}

// 72
#[test]
fn host_default_dom_methods_report_unsupported() {
    struct HandleOnlyHost;
    impl Host for HandleOnlyHost {
        fn log(&mut self, _message: &str) {}
        fn document_get_element_by_id(&mut self, _id: &str) -> Option<ElementId> {
            Some(ElementId(1))
        }
    }
    let mut host = HandleOnlyHost;
    let limits = JsLimits::default();

    let value = eval_with_host(
        "typeof document.getElementById('x').textContent",
        &limits,
        &mut host,
    )
    .expect("unsupported text read yields undefined");
    assert_eq!(value.as_str(), Some("undefined"));

    let value = eval_with_host(
        "document.getElementById('x').id === '' && document.getElementById('x').className === '' && document.getElementById('x').getAttribute('a') === null",
        &limits,
        &mut host,
    )
    .expect("unsupported attribute reads");
    assert_eq!(value.as_bool(), Some(true));

    for source in [
        "document.getElementById('x').textContent = 'y'",
        "document.getElementById('x').id = 'z'",
        "document.getElementById('x').setAttribute('a', 'b')",
    ] {
        match eval_with_host(source, &limits, &mut host) {
            Err(JsError::Host(message)) => assert!(!message.is_empty()),
            other => panic!("expected Host error for {source}, got {other:?}"),
        }
    }
}

// 73
#[test]
fn document_title_property_roundtrips_and_is_bounded() {
    let mut host = DomHost::new();
    let value = eval_dom(&mut host, "document.title").expect("initial title");
    assert_eq!(value.as_str(), Some(""));
    let value = eval_dom(
        &mut host,
        "document.title = 'New Title'; document.title",
    )
    .expect("title roundtrip");
    assert_eq!(value.as_str(), Some("New Title"));
    assert_eq!(host.title, "New Title");
    let value = eval_dom(&mut host, "document.title = 42; document.title").expect("string coercion");
    assert_eq!(value.as_str(), Some("42"));

    let error = eval_dom(&mut host, "document.title = 'x'.repeat(65)").expect_err("host bound");
    match error {
        JsError::Host(message) => assert!(message.contains("title")),
        other => panic!("expected Host error, got {other:?}"),
    }
    assert_eq!(host.title, "42");

    let limits = JsLimits {
        max_string_bytes: 4,
        ..JsLimits::default()
    };
    let error = eval_with_host("document.title = 'toolong'", &limits, &mut host)
        .expect_err("JS string limit");
    assert!(matches!(error, JsError::Range(_)), "got {error:?}");
}

// 74
#[test]
fn create_append_remove_child_roundtrip_and_move() {
    let mut host = DomHost::new();
    host.add_element(1, "first", "a");
    host.add_element(2, "second", "b");
    let value = eval_dom(
        &mut host,
        "const first = document.getElementById('first'); \
         const second = document.getElementById('second'); \
         const child = document.createElement('SPAN'); \
         const appended = first.appendChild(child); \
         const moved = second.appendChild(child); \
         const removed = second.removeChild(child); \
         (child !== null) && (typeof child === 'object') && \
         (appended === child) && (moved === child) && (removed === child) && \
         (first.appendChild(child) === child) && (document.createElement('div') !== child)",
    )
    .expect("tree script ok");
    assert_eq!(value.as_bool(), Some(true));
    assert_eq!(host.created_tags, vec!["span".to_string(), "div".to_string()]);
    // Child ends up appended to `first` as its only child and no longer under `second`.
    assert_eq!(host.children.get(&1).map(Vec::as_slice), Some(&[100u64][..]));

    assert_eq!(host.children.get(&2).map(Vec::as_slice), Some(&[][..]));
    assert_eq!(host.parents.get(&100), Some(&1));

    let value = eval_dom(&mut host, "document.createElement('my-el') !== null")
        .expect("custom tag ok");
    assert_eq!(value.as_bool(), Some(true));
    assert_eq!(host.created_tags.last().map(String::as_str), Some("my-el"));
}

// 75
#[test]
fn create_element_rejects_invalid_tags_as_type_errors() {
    let mut host = DomHost::new();
    for source in [
        "document.createElement('')",
        "document.createElement('a b')",
        "document.createElement('<p>')",
        "document.createElement('a/b')",
        "document.createElement('1abc')",
        "document.createElement('-x')",
        "document.createElement('bad!')",
        "document.createElement('bad\u{00e9}')",
        "document.createElement('a'.repeat(65))",
        "document.createElement(12)",
    ] {
        match eval_dom(&mut host, source) {
            Err(JsError::Type(message)) => {
                assert!(message.contains("invalid element tag name"), "{source}: {message}");
            }
            other => panic!("expected TypeError for {source}, got {other:?}"),
        }
    }
    assert!(host.created_tags.is_empty());
}

// 76
#[test]
fn create_element_host_rejection_is_a_host_error() {
    let mut host = DomHost::new();
    match eval_dom(&mut host, "document.createElement('reject')") {
        Err(JsError::Host(message)) => assert!(message.contains("rejected")),
        other => panic!("expected Host error, got {other:?}"),
    }

    let mut default_host = CaptureHost { lines: Vec::new() };
    match eval_with_host(
        "document.createElement('div')",
        &JsLimits::default(),
        &mut default_host,
    ) {
        Err(JsError::Host(message)) => assert!(message.contains("rejected")),
        other => panic!("expected Host error for default host, got {other:?}"),
    }
}

// 77
#[test]
fn append_and_remove_child_reject_bad_arguments_cycles_and_non_children() {
    let mut host = DomHost::new();
    host.add_element(1, "parent", "p");
    host.add_element(2, "other", "o");

    for source in [
        "document.getElementById('parent').appendChild('not-an-element')",
        "document.getElementById('parent').appendChild(null)",
        "document.getElementById('parent').removeChild(7)",
    ] {
        match eval_dom(&mut host, source) {
            Err(JsError::Type(message)) => assert!(message.contains("requires an element"), "{source}: {message}"),
            other => panic!("expected TypeError for {source}, got {other:?}"),
        }
    }

    // Self-append and ancestor cycles are rejected by the host.
    for source in [
        "const el = document.getElementById('parent'); el.appendChild(el)",
        "const a = document.getElementById('parent'); const b = document.createElement('div'); \
         a.appendChild(b); b.appendChild(a)",
    ] {
        match eval_dom(&mut host, source) {
            Err(JsError::Host(message)) => assert!(message.contains("appendChild"), "{source}: {message}"),
            other => panic!("expected Host error for {source}, got {other:?}"),
        }
    }

    let error = eval_dom(
        &mut host,
        "document.getElementById('parent').removeChild(document.getElementById('other'))",
    )
    .expect_err("non-child removal must fail");
    match error {
        JsError::Host(message) => assert!(message.contains("removeChild")),
        other => panic!("expected Host error, got {other:?}"),
    }
}

// 78
#[test]
fn host_default_creation_title_and_structure_methods_fail_closed() {
    struct HandleOnlyHost;
    impl Host for HandleOnlyHost {
        fn log(&mut self, _message: &str) {}
        fn document_get_element_by_id(&mut self, _id: &str) -> Option<ElementId> {
            Some(ElementId(1))
        }
    }
    let mut host = HandleOnlyHost;
    let limits = JsLimits::default();

    let value = eval_with_host(
        "typeof document === 'object' && typeof document.title === 'string' && \
         document.title === '' && typeof document.createElement === 'function' && \
         typeof document.getElementById('x').appendChild === 'function' && \
         typeof document.getElementById('x').removeChild === 'function'",
        &limits,
        &mut host,
    )
    .expect("default document shape");
    assert_eq!(value.as_bool(), Some(true));

    for source in [
        "document.title = 'x'",
        "document.createElement('div')",
        "document.getElementById('x').appendChild(document.getElementById('x'))",
        "document.getElementById('x').removeChild(document.getElementById('x'))",
    ] {
        match eval_with_host(source, &limits, &mut host) {
            Err(JsError::Host(message)) => assert!(!message.is_empty()),
            other => panic!("expected Host error for {source}, got {other:?}"),
        }
    }
}
