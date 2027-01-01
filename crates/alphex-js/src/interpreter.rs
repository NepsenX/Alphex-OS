//! Tree-walking interpreter for the Alphex JavaScript subset.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::ast::{
    ArrowBody, AssignOp, BinaryOp, Expr, FunctionDef, LogicalOp, Stmt, UnaryOp, UpdateOp, VarKind,
};
use crate::builtins;
use crate::parser;
use crate::value::{
    arg, loose_eq, property_key, strict_eq, to_number, FunctionBody, FunctionValue, Inner, Value,
};
use crate::{ElementId, Host, JsError, JsLimits};

/// A lexical environment holding variables and constants.
pub(crate) struct Env {
    /// Variable bindings.
    pub(crate) vars: HashMap<String, Value>,
    /// Names declared as `const` in this scope.
    pub(crate) consts: HashSet<String>,
    /// Enclosing environment.
    pub(crate) parent: Option<EnvRef>,
    /// Whether this environment is a function (or global) scope for `var`.
    pub(crate) is_function_scope: bool,
}

/// Shared reference to an environment.
pub(crate) type EnvRef = Rc<RefCell<Env>>;

/// Completion record for statement execution.
enum Control {
    Normal,
    Break,
    Continue,
    Return(Value),
}

/// Creates a fresh environment.
pub(crate) fn new_env(parent: Option<EnvRef>, is_function_scope: bool) -> EnvRef {
    Rc::new(RefCell::new(Env {
        vars: HashMap::new(),
        consts: HashSet::new(),
        parent,
        is_function_scope,
    }))
}

/// Looks up a variable through the environment chain.
pub(crate) fn lookup(env: &EnvRef, name: &str) -> Option<Value> {
    let mut current = Some(Rc::clone(env));
    while let Some(scope) = current {
        let borrowed = scope.borrow();
        if let Some(value) = borrowed.vars.get(name) {
            return Some(value.clone());
        }
        current = borrowed.parent.clone();
    }
    None
}

/// Assigns to an existing binding, or creates a property on the global
/// environment when the name is not declared anywhere.
fn assign_name(env: &EnvRef, name: &str, value: Value) -> Result<(), JsError> {
    let mut current = Some(Rc::clone(env));
    while let Some(scope) = current {
        let mut borrowed = scope.borrow_mut();
        if borrowed.vars.contains_key(name) {
            if borrowed.consts.contains(name) {
                return Err(JsError::Type(format!(
                    "Assignment to constant variable '{name}'"
                )));
            }
            borrowed.vars.insert(name.to_string(), value);
            return Ok(());
        }
        current = borrowed.parent.clone();
    }
    let mut root = Rc::clone(env);
    loop {
        let parent = root.borrow().parent.clone();
        match parent {
            Some(parent) => root = parent,
            None => break,
        }
    }
    root.borrow_mut().vars.insert(name.to_string(), value);
    Ok(())
}

/// Finds the nearest function-scope environment for `var` declarations.
fn var_scope(env: &EnvRef) -> EnvRef {
    let mut current = Rc::clone(env);
    loop {
        if current.borrow().is_function_scope {
            return current;
        }
        let parent = current.borrow().parent.clone();
        match parent {
            Some(parent) => current = parent,
            None => return current,
        }
    }
}

/// Declares a variable according to its declaration kind.
fn declare(env: &EnvRef, kind: VarKind, name: &str, value: Value) {
    match kind {
        VarKind::Var => {
            let scope = var_scope(env);
            scope.borrow_mut().vars.insert(name.to_string(), value);
        }
        VarKind::Let => {
            env.borrow_mut().vars.insert(name.to_string(), value);
        }
        VarKind::Const => {
            let mut borrowed = env.borrow_mut();
            borrowed.consts.insert(name.to_string());
            borrowed.vars.insert(name.to_string(), value);
        }
    }
}

/// The tree-walking JavaScript interpreter.
pub(crate) struct Interpreter<'h> {
    /// Host receiving `print`/`console` output.
    pub(crate) host: &'h mut dyn Host,
    /// Resource limits.
    pub(crate) limits: JsLimits,
    /// Executed step counter.
    pub(crate) steps: u64,
    /// Current call depth.
    pub(crate) depth: usize,
    /// Global environment.
    pub(crate) global: EnvRef,
    /// Dynamic `this` stack for non-arrow calls.
    pub(crate) this_stack: Vec<Value>,
    /// Completion value of the last expression statement.
    pub(crate) completion: Value,
}

impl<'h> Interpreter<'h> {
    /// Creates an interpreter with built-ins installed.
    pub(crate) fn new(limits: JsLimits, host: &'h mut dyn Host) -> Result<Self, JsError> {
        let global = new_env(None, true);
        let mut interp = Self {
            host,
            limits,
            steps: 0,
            depth: 0,
            global,
            this_stack: Vec::new(),
            completion: Value::undefined(),
        };
        builtins::install(&mut interp)?;
        Ok(interp)
    }

    /// Evaluates a source string.
    pub(crate) fn run(&mut self, source: &str) -> Result<Value, JsError> {
        if source.len() > self.limits.max_source_bytes {
            return Err(JsError::SourceTooLarge {
                bytes: source.len(),
                limit: self.limits.max_source_bytes,
            });
        }
        let program = parser::parse(source)?;
        let global = Rc::clone(&self.global);
        hoist_stmts(&program, &global);
        self.completion = Value::undefined();
        for stmt in &program {
            match self.exec_stmt(stmt, &global)? {
                Control::Normal => {}
                Control::Return(value) => {
                    self.completion = value;
                    break;
                }
                Control::Break | Control::Continue => {
                    return Err(JsError::Syntax {
                        line: 0,
                        message: "illegal break or continue outside a loop".to_string(),
                    });
                }
            }
        }
        Ok(self.completion.clone())
    }

    /// Counts one unit of work and enforces the step limit.
    pub(crate) fn tick(&mut self) -> Result<(), JsError> {
        self.steps = self.steps.saturating_add(1);
        if self.steps > self.limits.max_steps {
            return Err(JsError::StepLimit {
                limit: self.limits.max_steps,
            });
        }
        Ok(())
    }

    /// Produces a runtime `TypeError`.
    pub(crate) fn type_error(&self, message: impl Into<String>) -> JsError {
        JsError::Type(message.into())
    }

    /// Produces a runtime `RangeError`.
    pub(crate) fn range_error(&self, message: impl Into<String>) -> JsError {
        JsError::Range(message.into())
    }

    /// Checks that a string stays within the configured byte limit.
    pub(crate) fn check_string_len(&self, len: usize) -> Result<(), JsError> {
        if len > self.limits.max_string_bytes {
            return Err(JsError::Range(format!(
                "string length {} exceeds limit {}",
                len, self.limits.max_string_bytes
            )));
        }
        Ok(())
    }

    fn lookup_value(&self, env: &EnvRef, name: &str) -> Result<Value, JsError> {
        lookup(env, name).ok_or_else(|| JsError::Reference(format!("{name} is not defined")))
    }

    fn read_target(&mut self, target: &Expr, env: &EnvRef) -> Result<Value, JsError> {
        match target {
            Expr::Ident(name) => self.lookup_value(env, name),
            Expr::Member {
                object,
                property,
                computed,
            } => {
                let base = self.eval_expr(object, env)?;
                let key = if *computed {
                    let key_value = self.eval_expr(property, env)?;
                    property_key(&key_value)
                } else {
                    match property.as_ref() {
                        Expr::String(s) => s.clone(),
                        _ => return Err(self.type_error("invalid property access")),
                    }
                };
                self.get_property(&base, &key)
            }
            _ => Err(self.type_error("invalid assignment target")),
        }
    }

    fn write_target(
        &mut self,
        target: &Expr,
        env: &EnvRef,
        value: Value,
    ) -> Result<(), JsError> {
        match target {
            Expr::Ident(name) => assign_name(env, name, value),
            Expr::Member {
                object,
                property,
                computed,
            } => {
                let base = self.eval_expr(object, env)?;
                let key = if *computed {
                    let key_value = self.eval_expr(property, env)?;
                    property_key(&key_value)
                } else {
                    match property.as_ref() {
                        Expr::String(s) => s.clone(),
                        _ => return Err(self.type_error("invalid property access")),
                    }
                };
                self.set_property(&base, &key, value)
            }
            _ => Err(self.type_error("invalid assignment target")),
        }
    }

    fn add_values(&mut self, left: Value, right: Value) -> Result<Value, JsError> {
        let left_is_stringish = matches!(
            left.0,
            Inner::String(_)
                | Inner::Array(_)
                | Inner::Object(_)
                | Inner::Error(_)
                | Inner::Function(_)
                | Inner::Native(_)
        );
        let right_is_stringish = matches!(
            right.0,
            Inner::String(_)
                | Inner::Array(_)
                | Inner::Object(_)
                | Inner::Error(_)
                | Inner::Function(_)
                | Inner::Native(_)
        );
        if left_is_stringish || right_is_stringish {
            let a = left.to_js_string();
            let b = right.to_js_string();
            self.check_string_len(a.len().saturating_add(b.len()))?;
            let mut out = a;
            out.push_str(&b);
            Ok(Value::string(out))
        } else {
            Ok(Value::number(to_number(&left) + to_number(&right)))
        }
    }

    fn binary_op(&mut self, op: BinaryOp, left: Value, right: Value) -> Result<Value, JsError> {
        Ok(match op {
            BinaryOp::Add => return self.add_values(left, right),
            BinaryOp::Sub => Value::number(to_number(&left) - to_number(&right)),
            BinaryOp::Mul => Value::number(to_number(&left) * to_number(&right)),
            BinaryOp::Div => Value::number(to_number(&left) / to_number(&right)),
            BinaryOp::Rem => Value::number(to_number(&left) % to_number(&right)),
            BinaryOp::Pow => Value::number(to_number(&left).powf(to_number(&right))),
            BinaryOp::LooseEq => Value::bool(loose_eq(&left, &right)),
            BinaryOp::LooseNe => Value::bool(!loose_eq(&left, &right)),
            BinaryOp::StrictEq => Value::bool(strict_eq(&left, &right)),
            BinaryOp::StrictNe => Value::bool(!strict_eq(&left, &right)),
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                if let (Inner::String(a), Inner::String(b)) = (&left.0, &right.0) {
                    let result = match op {
                        BinaryOp::Lt => a < b,
                        BinaryOp::Le => a <= b,
                        BinaryOp::Gt => a > b,
                        BinaryOp::Ge => a >= b,
                        _ => unreachable!(),
                    };
                    Value::bool(result)
                } else {
                    let a = to_number(&left);
                    let b = to_number(&right);
                    let result = match op {
                        BinaryOp::Lt => a < b,
                        BinaryOp::Le => a <= b,
                        BinaryOp::Gt => a > b,
                        BinaryOp::Ge => a >= b,
                        _ => unreachable!(),
                    };
                    Value::bool(result)
                }
            }
            BinaryOp::BitAnd => {
                Value::number((to_int32(to_number(&left)) & to_int32(to_number(&right))) as f64)
            }
            BinaryOp::BitOr => {
                Value::number((to_int32(to_number(&left)) | to_int32(to_number(&right))) as f64)
            }
            BinaryOp::BitXor => {
                Value::number((to_int32(to_number(&left)) ^ to_int32(to_number(&right))) as f64)
            }
            BinaryOp::Shl => {
                let shift = (to_uint32(to_number(&right)) & 31) as u32;
                Value::number(
                    (to_int32(to_number(&left)) << shift) as f64,
                )
            }
            BinaryOp::Shr => {
                let shift = (to_uint32(to_number(&right)) & 31) as u32;
                Value::number(
                    (to_int32(to_number(&left)) >> shift) as f64,
                )
            }
            BinaryOp::UShr => {
                let shift = (to_uint32(to_number(&right)) & 31) as u32;
                Value::number(
                    ((to_int32(to_number(&left)) as u32) >> shift) as f64,
                )
            }
        })
    }

    fn eval_expr(&mut self, expr: &Expr, env: &EnvRef) -> Result<Value, JsError> {
        self.tick()?;
        match expr {
            Expr::Number(n) => Ok(Value::number(*n)),
            Expr::String(s) => Ok(Value::string(s.clone())),
            Expr::Bool(b) => Ok(Value::bool(*b)),
            Expr::Null => Ok(Value::null()),
            Expr::Undefined => Ok(Value::undefined()),
            Expr::Ident(name) => self.lookup_value(env, name),
            Expr::This => Ok(self.this_stack.last().cloned().unwrap_or_else(Value::undefined)),
            Expr::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.eval_expr(item, env)?);
                }
                if out.len() > self.limits.max_array_length {
                    return Err(self.range_error(format!(
                        "array length {} exceeds limit {}",
                        out.len(),
                        self.limits.max_array_length
                    )));
                }
                Ok(Value::array(out))
            }
            Expr::Object(props) => {
                let mut out: Vec<(String, Value)> = Vec::with_capacity(props.len());
                for (key, value_expr) in props {
                    let value = self.eval_expr(value_expr, env)?;
                    if let Some(slot) = out.iter_mut().find(|(k, _)| k == key) {
                        slot.1 = value;
                    } else {
                        out.push((key.clone(), value));
                    }
                }
                Ok(Value::object(out))
            }
            Expr::Function(def) => Ok(self.make_function(def, env, false)),
            Expr::Arrow { params, body } => {
                let body = match body {
                    ArrowBody::Block(statements) => FunctionBody::Block(statements.clone()),
                    ArrowBody::Expr(expr) => FunctionBody::Expr(expr.clone()),
                };
                Ok(Value::function(FunctionValue {
                    name: None,
                    params: params.clone(),
                    body,
                    closure: Rc::clone(env),
                    is_arrow: true,
                }))
            }
            Expr::Unary { op, arg } => match op {
                UnaryOp::Typeof => {
                    let value = match arg.as_ref() {
                        Expr::Ident(name) => lookup(env, name).unwrap_or_else(Value::undefined),
                        other => self.eval_expr(other, env)?,
                    };
                    Ok(Value::string(value.type_of()))
                }
                UnaryOp::Not => {
                    let value = self.eval_expr(arg, env)?;
                    Ok(Value::bool(!value.is_truthy()))
                }
                UnaryOp::Neg => {
                    let value = self.eval_expr(arg, env)?;
                    Ok(Value::number(-to_number(&value)))
                }
                UnaryOp::Plus => {
                    let value = self.eval_expr(arg, env)?;
                    Ok(Value::number(to_number(&value)))
                }
                UnaryOp::BitNot => {
                    let value = self.eval_expr(arg, env)?;
                    Ok(Value::number((!to_int32(to_number(&value))) as f64))
                }
                UnaryOp::Void => {
                    let _ = self.eval_expr(arg, env)?;
                    Ok(Value::undefined())
                }
            },
            Expr::Update { op, prefix, target } => {
                let old = self.read_target(target, env)?;
                let delta = match op {
                    UpdateOp::Inc => 1.0,
                    UpdateOp::Dec => -1.0,
                };
                let new = Value::number(to_number(&old) + delta);
                self.write_target(target, env, new.clone())?;
                Ok(if *prefix { new } else { old })
            }
            Expr::Binary { op, left, right } => {
                let left_value = self.eval_expr(left, env)?;
                let right_value = self.eval_expr(right, env)?;
                self.binary_op(*op, left_value, right_value)
            }
            Expr::Logical { op, left, right } => {
                let left_value = self.eval_expr(left, env)?;
                let short_circuit = match op {
                    LogicalOp::And => !left_value.is_truthy(),
                    LogicalOp::Or => left_value.is_truthy(),
                    LogicalOp::Nullish => !left_value.is_nullish(),
                };
                if short_circuit {
                    Ok(left_value)
                } else {
                    self.eval_expr(right, env)
                }
            }
            Expr::Assign { op, target, value } => {
                let new_value = match op {
                    AssignOp::Assign => self.eval_expr(value, env)?,
                    _ => {
                        let old = self.read_target(target, env)?;
                        let rhs = self.eval_expr(value, env)?;
                        let binary = match op {
                            AssignOp::Add => BinaryOp::Add,
                            AssignOp::Sub => BinaryOp::Sub,
                            AssignOp::Mul => BinaryOp::Mul,
                            AssignOp::Div => BinaryOp::Div,
                            AssignOp::Rem => BinaryOp::Rem,
                            AssignOp::Assign => unreachable!(),
                        };
                        self.binary_op(binary, old, rhs)?
                    }
                };
                self.write_target(target, env, new_value.clone())?;
                Ok(new_value)
            }
            Expr::Conditional {
                test,
                consequent,
                alternate,
            } => {
                let condition = self.eval_expr(test, env)?;
                if condition.is_truthy() {
                    self.eval_expr(consequent, env)
                } else {
                    self.eval_expr(alternate, env)
                }
            }
            Expr::Call { callee, args } => {
                let (function, this) = match callee.as_ref() {
                    Expr::Member {
                        object,
                        property,
                        computed,
                    } => {
                        let base = self.eval_expr(object, env)?;
                        let key = if *computed {
                            let key_value = self.eval_expr(property, env)?;
                            property_key(&key_value)
                        } else {
                            match property.as_ref() {
                                Expr::String(s) => s.clone(),
                                _ => return Err(self.type_error("invalid property access")),
                            }
                        };
                        let function = self.get_property(&base, &key)?;
                        (function, base)
                    }
                    other => (self.eval_expr(other, env)?, Value::undefined()),
                };
                let mut evaluated = Vec::with_capacity(args.len());
                for arg_expr in args {
                    evaluated.push(self.eval_expr(arg_expr, env)?);
                }
                self.call_value(&function, &this, &evaluated)
            }
            Expr::New { callee, args } => {
                let function = self.eval_expr(callee, env)?;
                let mut evaluated = Vec::with_capacity(args.len());
                for arg_expr in args {
                    evaluated.push(self.eval_expr(arg_expr, env)?);
                }
                let instance = Value::object(Vec::new());
                let result = self.call_value(&function, &instance, &evaluated)?;
                if result.is_object_like() {
                    Ok(result)
                } else {
                    Ok(instance)
                }
            }
            Expr::Member {
                object,
                property,
                computed,
            } => {
                let base = self.eval_expr(object, env)?;
                let key = if *computed {
                    let key_value = self.eval_expr(property, env)?;
                    property_key(&key_value)
                } else {
                    match property.as_ref() {
                        Expr::String(s) => s.clone(),
                        _ => return Err(self.type_error("invalid property access")),
                    }
                };
                self.get_property(&base, &key)
            }
            Expr::Sequence(items) => {
                let mut last = Value::undefined();
                for item in items {
                    last = self.eval_expr(item, env)?;
                }
                Ok(last)
            }
        }
    }

    fn make_function(&self, def: &FunctionDef, env: &EnvRef, is_arrow: bool) -> Value {
        Value::function(FunctionValue {
            name: def.name.clone(),
            params: def.params.clone(),
            body: FunctionBody::Block(def.body.clone()),
            closure: Rc::clone(env),
            is_arrow,
        })
    }

    fn exec_stmts(&mut self, stmts: &[Stmt], env: &EnvRef) -> Result<Control, JsError> {
        for stmt in stmts {
            let control = self.exec_stmt(stmt, env)?;
            if !matches!(control, Control::Normal) {
                return Ok(control);
            }
        }
        Ok(Control::Normal)
    }

    fn exec_stmt(&mut self, stmt: &Stmt, env: &EnvRef) -> Result<Control, JsError> {
        self.tick()?;
        match stmt {
            Stmt::Expr(expr) => {
                let value = self.eval_expr(expr, env)?;
                self.completion = value;
                Ok(Control::Normal)
            }
            Stmt::Block(statements) => {
                let child = new_env(Some(Rc::clone(env)), false);
                self.exec_stmts(statements, &child)
            }
            Stmt::VarDecl { kind, declarations } => {
                for (name, init) in declarations {
                    match kind {
                        VarKind::Var => {
                            if let Some(init_expr) = init {
                                let value = self.eval_expr(init_expr, env)?;
                                let scope = var_scope(env);
                                scope.borrow_mut().vars.insert(name.clone(), value);
                            }
                        }
                        VarKind::Let | VarKind::Const => {
                            let value = match init {
                                Some(init_expr) => self.eval_expr(init_expr, env)?,
                                None => Value::undefined(),
                            };
                            declare(env, *kind, name, value);
                        }
                    }
                }
                Ok(Control::Normal)
            }
            Stmt::FunctionDecl(_) => Ok(Control::Normal),
            Stmt::If {
                test,
                consequent,
                alternate,
            } => {
                let condition = self.eval_expr(test, env)?;
                if condition.is_truthy() {
                    self.exec_stmt(consequent, env)
                } else if let Some(alternate) = alternate {
                    self.exec_stmt(alternate, env)
                } else {
                    Ok(Control::Normal)
                }
            }
            Stmt::While { test, body } => {
                loop {
                    self.tick()?;
                    let condition = self.eval_expr(test, env)?;
                    if !condition.is_truthy() {
                        break;
                    }
                    match self.exec_stmt(body, env)? {
                        Control::Normal | Control::Continue => {}
                        Control::Break => break,
                        Control::Return(value) => return Ok(Control::Return(value)),
                    }
                }
                Ok(Control::Normal)
            }
            Stmt::DoWhile { body, test } => {
                loop {
                    self.tick()?;
                    match self.exec_stmt(body, env)? {
                        Control::Normal | Control::Continue => {}
                        Control::Break => break,
                        Control::Return(value) => return Ok(Control::Return(value)),
                    }
                    let condition = self.eval_expr(test, env)?;
                    if !condition.is_truthy() {
                        break;
                    }
                }
                Ok(Control::Normal)
            }
            Stmt::For {
                init,
                test,
                update,
                body,
            } => {
                let loop_env = new_env(Some(Rc::clone(env)), false);
                if let Some(init) = init {
                    self.exec_stmt(init, &loop_env)?;
                }
                loop {
                    self.tick()?;
                    if let Some(test) = test {
                        let condition = self.eval_expr(test, &loop_env)?;
                        if !condition.is_truthy() {
                            break;
                        }
                    }
                    match self.exec_stmt(body, &loop_env)? {
                        Control::Normal | Control::Continue => {}
                        Control::Break => break,
                        Control::Return(value) => return Ok(Control::Return(value)),
                    }
                    if let Some(update) = update {
                        self.eval_expr(update, &loop_env)?;
                    }
                }
                Ok(Control::Normal)
            }
            Stmt::Return(expr) => {
                let value = match expr {
                    Some(expr) => self.eval_expr(expr, env)?,
                    None => Value::undefined(),
                };
                Ok(Control::Return(value))
            }
            Stmt::Break => Ok(Control::Break),
            Stmt::Continue => Ok(Control::Continue),
            Stmt::Throw(expr) => {
                let value = self.eval_expr(expr, env)?;
                Err(JsError::Exception(value))
            }
            Stmt::Try {
                block,
                catch,
                finally,
            } => {
                let try_env = new_env(Some(Rc::clone(env)), false);
                let mut outcome = self.exec_stmts(block, &try_env);
                if let Err(error) = &outcome {
                    if let Some((param, catch_body)) = catch {
                        if error.is_catchable() {
                            let catch_env = new_env(Some(Rc::clone(env)), false);
                            let thrown = error.to_exception_value();
                            declare(&catch_env, VarKind::Let, param, thrown);
                            outcome = self.exec_stmts(catch_body, &catch_env);
                        }
                    }
                }
                if let Some(finally_body) = finally {
                    let finally_env = new_env(Some(Rc::clone(env)), false);
                    let finally_outcome = self.exec_stmts(finally_body, &finally_env);
                    match finally_outcome {
                        Ok(Control::Normal) => {}
                        other => outcome = other,
                    }
                }
                outcome
            }
            Stmt::Empty => Ok(Control::Normal),
        }
    }

    /// Calls a callable value with the given `this` and arguments.
    pub(crate) fn call_value(
        &mut self,
        callee: &Value,
        this: &Value,
        args: &[Value],
    ) -> Result<Value, JsError> {
        self.tick()?;
        if self.depth >= self.limits.max_depth {
            return Err(JsError::DepthLimit {
                limit: self.limits.max_depth,
            });
        }
        match &callee.0 {
            Inner::Function(function) => {
                let function = Rc::clone(function);
                self.depth += 1;
                let result = self.call_user_function(&function, this, args);
                self.depth -= 1;
                result
            }
            Inner::Native(native) => {
                let native = Rc::clone(native);
                self.depth += 1;
                let result = (native.func)(self, this, args);
                self.depth -= 1;
                result
            }
            _ => Err(self.type_error(format!(
                "{} is not a function",
                callee.to_js_string()
            ))),
        }
    }

    fn call_user_function(
        &mut self,
        function: &FunctionValue,
        this: &Value,
        args: &[Value],
    ) -> Result<Value, JsError> {
        let call_env = new_env(Some(Rc::clone(&function.closure)), true);
        for (index, param) in function.params.iter().enumerate() {
            let value = args.get(index).cloned().unwrap_or_else(Value::undefined);
            call_env.borrow_mut().vars.insert(param.clone(), value);
        }
        if !function.is_arrow {
            call_env
                .borrow_mut()
                .vars
                .insert("arguments".to_string(), Value::array(args.to_vec()));
            if let Some(name) = &function.name {
                let self_value = Value::function(function.clone());
                call_env
                    .borrow_mut()
                    .vars
                    .insert(name.clone(), self_value);
            }
        }
        let pushed_this = if function.is_arrow {
            false
        } else {
            self.this_stack.push(this.clone());
            true
        };
        let result = match &function.body {
            FunctionBody::Block(statements) => {
                hoist_stmts(statements, &call_env);
                match self.exec_stmts(statements, &call_env) {
                    Ok(Control::Return(value)) => Ok(value),
                    Ok(_) => Ok(Value::undefined()),
                    Err(error) => Err(error),
                }
            }
            FunctionBody::Expr(expr) => self.eval_expr(expr, &call_env),
        };
        if pushed_this {
            self.this_stack.pop();
        }
        result
    }

    /// Reads a property from a value.
    pub(crate) fn get_property(&mut self, base: &Value, key: &str) -> Result<Value, JsError> {
        match &base.0 {
            Inner::Undefined | Inner::Null => Err(self.type_error(format!(
                "Cannot read properties of {} (reading '{key}')",
                base.to_js_string()
            ))),
            Inner::Document => match key {
                "title" => {
                    let title = self.host.document_get_title().unwrap_or_default();
                    self.check_string_len(title.len())?;
                    Ok(Value::string(title))
                }
                "getElementById" => Ok(Value::native(
                    "getElementById",
                    builtins::document_get_element_by_id,
                )),
                "createElement" => Ok(Value::native(
                    "createElement",
                    builtins::document_create_element,
                )),
                "toString" => Ok(Value::native("toString", generic_to_string)),
                _ => Ok(Value::undefined()),
            },
            Inner::String(s) => {
                if key == "length" {
                    return Ok(Value::number(s.chars().count() as f64));
                }
                if let Some(method) = builtins::string_method(key) {
                    return Ok(method);
                }
                Ok(Value::undefined())
            }
            Inner::Number(_) => {
                if key == "toString" {
                    return Ok(Value::native("toString", number_to_string_method));
                }
                if key == "toFixed" {
                    return Ok(Value::native("toFixed", number_to_fixed_method));
                }
                Ok(Value::undefined())
            }
            Inner::Bool(_) => {
                if key == "toString" {
                    return Ok(Value::native("toString", generic_to_string));
                }
                Ok(Value::undefined())
            }
            Inner::Array(items) => {
                if key == "length" {
                    return Ok(Value::number(items.borrow().len() as f64));
                }
                if let Some(method) = builtins::array_method(key) {
                    return Ok(method);
                }
                if key == "toString" {
                    return Ok(Value::native("toString", generic_to_string));
                }
                if key == "hasOwnProperty" {
                    return Ok(Value::native("hasOwnProperty", has_own_property));
                }
                if let Ok(index) = key.parse::<usize>() {
                    let borrowed = items.borrow();
                    return Ok(borrowed.get(index).cloned().unwrap_or_else(Value::undefined));
                }
                Ok(Value::undefined())
            }
            Inner::Object(props) => {
                if let Some(value) = props
                    .borrow()
                    .iter()
                    .find(|(k, _)| k == key)
                    .map(|(_, v)| v.clone())
                {
                    return Ok(value);
                }
                if key == "toString" {
                    return Ok(Value::native("toString", generic_to_string));
                }
                if key == "hasOwnProperty" {
                    return Ok(Value::native("hasOwnProperty", has_own_property));
                }
                Ok(Value::undefined())
            }
            Inner::Error(error) => match key {
                "name" => Ok(Value::string(error.name.clone())),
                "message" => Ok(Value::string(error.message.clone())),
                "toString" => Ok(Value::native("toString", error_to_string)),
                _ => Ok(Value::undefined()),
            },
            Inner::Function(function) => match key {
                "name" => Ok(Value::string(function.name.clone().unwrap_or_default())),
                "length" => Ok(Value::number(function.params.len() as f64)),
                "toString" => Ok(Value::native("toString", generic_to_string)),
                _ => Ok(Value::undefined()),
            },
            Inner::Native(function) => {
                if function.name == "Array" && key == "isArray" {
                    return Ok(Value::native("isArray", builtins::array_is_array));
                }
                if function.name == "Object" && key == "keys" {
                    return Ok(Value::native("keys", builtins::object_keys));
                }
                match key {
                    "name" => Ok(Value::string(function.name)),
                    "toString" => Ok(Value::native("toString", generic_to_string)),
                    _ => Ok(Value::undefined()),
                }
            }
            Inner::Element(id) => {
                let id = *id;
                match key {
                    "textContent" | "innerText" => {
                        match self.host.element_get_text(id) {
                            Some(text) => {
                                self.check_string_len(text.len())?;
                                Ok(Value::string(text))
                            }
                            None => Ok(Value::undefined()),
                        }
                    }
                    "id" => {
                        let value = self
                            .host
                            .element_get_attribute(id, "id")
                            .unwrap_or_default();
                        self.check_string_len(value.len())?;
                        Ok(Value::string(value))
                    }
                    "className" => {
                        let value = self
                            .host
                            .element_get_attribute(id, "class")
                            .unwrap_or_default();
                        self.check_string_len(value.len())?;
                        Ok(Value::string(value))
                    }
                    "getAttribute" => {
                        Ok(Value::native("getAttribute", builtins::element_get_attribute))
                    }
                    "setAttribute" => {
                        Ok(Value::native("setAttribute", builtins::element_set_attribute))
                    }
                    "appendChild" => {
                        Ok(Value::native("appendChild", builtins::element_append_child))
                    }
                    "removeChild" => {
                        Ok(Value::native("removeChild", builtins::element_remove_child))
                    }
                    "toString" => Ok(Value::native("toString", generic_to_string)),
                    _ => Ok(Value::undefined()),
                }
            }
        }
    }

    /// Sets an ASCII-lowercased attribute on an element through the host.
    pub(crate) fn set_element_attribute(
        &mut self,
        element: ElementId,
        name: &str,
        value: &str,
    ) -> Result<(), JsError> {
        self.check_string_len(name.len())?;
        self.check_string_len(value.len())?;
        if self.host.element_set_attribute(element, name, value) {
            Ok(())
        } else {
            Err(JsError::Host(format!(
                "element attribute '{name}' was rejected by the host"
            )))
        }
    }

    /// Writes a property on a value.
    pub(crate) fn set_property(
        &mut self,
        base: &Value,
        key: &str,
        value: Value,
    ) -> Result<(), JsError> {
        match &base.0 {
            Inner::Undefined | Inner::Null => Err(self.type_error(format!(
                "Cannot set properties of {} (setting '{key}')",
                base.to_js_string()
            ))),
            Inner::Array(items) => {
                if key == "length" {
                    let n = to_number(&value);
                    if !n.is_finite() || n < 0.0 || n.fract() != 0.0 {
                        return Err(self.range_error("Invalid array length"));
                    }
                    let len = n as usize;
                    if len > self.limits.max_array_length {
                        return Err(self.range_error(format!(
                            "array length {len} exceeds limit {}",
                            self.limits.max_array_length
                        )));
                    }
                    items.borrow_mut().resize(len, Value::undefined());
                    return Ok(());
                }
                if let Ok(index) = key.parse::<usize>() {
                    if index >= self.limits.max_array_length {
                        return Err(self.range_error(format!(
                            "array index {index} exceeds limit {}",
                            self.limits.max_array_length
                        )));
                    }
                    let mut borrowed = items.borrow_mut();
                    if index >= borrowed.len() {
                        borrowed.resize(index + 1, Value::undefined());
                    }
                    borrowed[index] = value;
                }
                Ok(())
            }
            Inner::Object(props) => {
                let mut borrowed = props.borrow_mut();
                if let Some(slot) = borrowed.iter_mut().find(|(k, _)| k == key) {
                    slot.1 = value;
                } else {
                    borrowed.push((key.to_string(), value));
                }
                Ok(())
            }
            Inner::Document => {
                match key {
                    "title" => {
                        let title = value.to_js_string();
                        self.check_string_len(title.len())?;
                        if self.host.document_set_title(&title) {
                            Ok(())
                        } else {
                            Err(JsError::Host(
                                "document title update was rejected by the host".to_string(),
                            ))
                        }
                    }
                    _ => Ok(()),
                }
            }
            Inner::Error(_) | Inner::String(_) | Inner::Number(_) | Inner::Bool(_) => Ok(()),
            Inner::Function(_) | Inner::Native(_) => Ok(()),
            Inner::Element(id) => {
                let id = *id;
                match key {
                    "textContent" | "innerText" => {
                        let text = value.to_js_string();
                        self.check_string_len(text.len())?;
                        if self.host.element_set_text(id, &text) {
                            Ok(())
                        } else {
                            Err(JsError::Host(
                                "element text update was rejected by the host".to_string(),
                            ))
                        }
                    }
                    "id" => {
                        let text = value.to_js_string();
                        self.set_element_attribute(id, "id", &text)
                    }
                    "className" => {
                        let text = value.to_js_string();
                        self.set_element_attribute(id, "class", &text)
                    }
                    _ => Ok(()),
                }
            }
        }
    }
}

fn hoist_stmts(stmts: &[Stmt], env: &EnvRef) {
    for stmt in stmts {
        match stmt {
            Stmt::VarDecl {
                kind: VarKind::Var,
                declarations,
            } => {
                let mut borrowed = env.borrow_mut();
                for (name, _) in declarations {
                    borrowed
                        .vars
                        .entry(name.clone())
                        .or_insert_with(Value::undefined);
                }
            }
            Stmt::FunctionDecl(def) => {
                let name = def.name.clone().unwrap_or_default();
                let function = Value::function(FunctionValue {
                    name: def.name.clone(),
                    params: def.params.clone(),
                    body: FunctionBody::Block(def.body.clone()),
                    closure: Rc::clone(env),
                    is_arrow: false,
                });
                env.borrow_mut().vars.insert(name, function);
            }
            Stmt::Block(statements) => hoist_stmts(statements, env),
            Stmt::If {
                consequent,
                alternate,
                ..
            } => {
                hoist_stmts(std::slice::from_ref(consequent.as_ref()), env);
                if let Some(alternate) = alternate {
                    hoist_stmts(std::slice::from_ref(alternate.as_ref()), env);
                }
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => {
                hoist_stmts(std::slice::from_ref(body.as_ref()), env);
            }
            Stmt::For { init, body, .. } => {
                if let Some(init) = init {
                    hoist_stmts(std::slice::from_ref(init.as_ref()), env);
                }
                hoist_stmts(std::slice::from_ref(body.as_ref()), env);
            }
            Stmt::Try {
                block,
                catch,
                finally,
            } => {
                hoist_stmts(block, env);
                if let Some((_, catch_body)) = catch {
                    hoist_stmts(catch_body, env);
                }
                if let Some(finally_body) = finally {
                    hoist_stmts(finally_body, env);
                }
            }
            Stmt::Expr(_)
            | Stmt::VarDecl { .. }
            | Stmt::Return(_)
            | Stmt::Break
            | Stmt::Continue
            | Stmt::Throw(_)
            | Stmt::Empty => {}
        }
    }
}

/// Converts a number to a signed 32-bit integer using JavaScript `ToInt32`.
fn to_int32(n: f64) -> i32 {
    if !n.is_finite() || n == 0.0 {
        return 0;
    }
    let truncated = n.trunc() % 4_294_967_296.0;
    let normalized = if truncated < 0.0 {
        truncated + 4_294_967_296.0
    } else {
        truncated
    };
    (normalized as u32) as i32
}

/// Converts a number to an unsigned 32-bit integer using JavaScript `ToUint32`.
fn to_uint32(n: f64) -> u32 {
    to_int32(n) as u32
}

fn error_to_string(
    _interp: &mut Interpreter<'_>,
    _this: &Value,
    _args: &[Value],
) -> Result<Value, JsError> {
    Ok(Value::string(_this.to_js_string()))
}

fn generic_to_string(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    _args: &[Value],
) -> Result<Value, JsError> {
    Ok(Value::string(this.to_js_string()))
}


fn has_own_property(
    _interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let key = arg(args, 0).to_js_string();
    let found = match &this.0 {
        Inner::Object(props) => props.borrow().iter().any(|(k, _)| *k == key),
        Inner::Array(items) => {
            key == "length"
                || key
                    .parse::<usize>()
                    .is_ok_and(|index| index < items.borrow().len())
        }
        Inner::Error(error) => key == "name" || key == "message" || key == "toString"
            || {
                let _ = error;
                false
            },
        _ => false,
    };
    Ok(Value::bool(found))
}

fn number_to_string_method(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let n = to_number(this);
    let radix = args.first().map(|v| to_number(v)).unwrap_or(10.0);
    if radix == 10.0 || args.is_empty() {
        return Ok(Value::string(crate::value::number_to_string(n)));
    }
    if !(2.0..=36.0).contains(&radix) || radix.fract() != 0.0 {
        return Err(interp.range_error("toString() radix must be an integer between 2 and 36"));
    }
    if !n.is_finite() {
        return Ok(Value::string(crate::value::number_to_string(n)));
    }
    let radix = radix as u32;
    let negative = n < 0.0;
    let mut int = n.abs().trunc();
    if int == 0.0 {
        return Ok(Value::string("0"));
    }
    let digits = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    while int >= 1.0 {
        let rem = (int % f64::from(radix)) as usize;
        out.push(digits[rem.min(35)]);
        int = (int / f64::from(radix)).floor();
    }
    if negative {
        out.push(b'-');
    }
    out.reverse();
    Ok(Value::string(String::from_utf8_lossy(&out).into_owned()))
}

fn number_to_fixed_method(
    interp: &mut Interpreter<'_>,
    this: &Value,
    args: &[Value],
) -> Result<Value, JsError> {
    let n = to_number(this);
    let digits = args.first().map(|v| to_number(v)).unwrap_or(0.0);
    if !digits.is_finite() {
        return Err(interp.range_error("toFixed() digits argument must be finite"));
    }
    let digits = digits.trunc();
    if !(0.0..=100.0).contains(&digits) {
        return Err(interp.range_error("toFixed() digits argument must be between 0 and 100"));
    }
    if !n.is_finite() {
        return Ok(Value::string(crate::value::number_to_string(n)));
    }
    Ok(Value::string(format!("{:.*}", digits as usize, n)))
}

