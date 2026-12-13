use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::io::Write;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use crate::ast::*;
use crate::resolve::{DefId, DefKind, ResolutionMap};
use crate::source::{Span, StringInterner, Symbol};
use crate::stdlib::StdFnSig;

/// Maximum Swan call depth. The interpreter normally runs on a
/// large-stack thread (see `driver::INTERP_STACK_SIZE`), which makes
/// this guard reachable well before any host stack overflow:
/// exceeding it is a graceful runtime error, never a process crash.
const MAX_CALL_DEPTH: usize = 8192;

#[derive(Clone, Debug)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Char(char),
    String(String),
    Array(Vec<Value>),
    Tuple(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Set(Vec<Value>),
    Range {
        start: i64,
        end: i64,
        inclusive: bool,
    },
    Struct {
        def_id: DefId,
        fields: HashMap<Symbol, Value>,
    },
    Enum {
        def_id: DefId,
        variant: Symbol,
        fields: Vec<Value>,
    },
    Function(DefId),
    Closure {
        params: Vec<DefId>,
        body: Box<Expr>,
        env: HashMap<DefId, Value>,
    },
    Ref {
        frame_idx: usize,
        def_id: DefId,
    },
    Future(i64),
    Unit,
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Float(a), Value::Float(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Char(a), Value::Char(b)) => a == b,
            (Value::String(a), Value::String(b)) => a == b,
            (Value::Array(a), Value::Array(b)) => a == b,
            (Value::Tuple(a), Value::Tuple(b)) => a == b,
            (Value::Map(a), Value::Map(b)) => a == b,
            (Value::Set(a), Value::Set(b)) => a == b,
            (
                Value::Range {
                    start: s1,
                    end: e1,
                    inclusive: i1,
                },
                Value::Range {
                    start: s2,
                    end: e2,
                    inclusive: i2,
                },
            ) => s1 == s2 && e1 == e2 && i1 == i2,
            (
                Value::Struct {
                    def_id: d1,
                    fields: f1,
                },
                Value::Struct {
                    def_id: d2,
                    fields: f2,
                },
            ) => d1 == d2 && f1 == f2,
            (
                Value::Enum {
                    def_id: d1,
                    variant: v1,
                    fields: f1,
                },
                Value::Enum {
                    def_id: d2,
                    variant: v2,
                    fields: f2,
                },
            ) => d1 == d2 && v1 == v2 && f1 == f2,
            (Value::Function(a), Value::Function(b)) => a == b,
            (
                Value::Ref {
                    frame_idx: fa,
                    def_id: da,
                },
                Value::Ref {
                    frame_idx: fb,
                    def_id: db,
                },
            ) => fa == fb && da == db,
            (Value::Unit, Value::Unit) => true,
            _ => false,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Int(v) => write!(f, "{}", v),
            Value::Float(v) => write!(f, "{}", v),
            Value::Bool(v) => write!(f, "{}", v),
            Value::Char(v) => write!(f, "{}", v),
            Value::String(v) => write!(f, "{}", v),
            Value::Array(items) => {
                write!(f, "[")?;
                for (i, it) in items.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", it)?;
                }
                write!(f, "]")
            }
            Value::Tuple(items) => {
                write!(f, "(")?;
                for (i, it) in items.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", it)?;
                }
                write!(f, ")")
            }
            Value::Range {
                start,
                end,
                inclusive,
            } => {
                if *inclusive {
                    write!(f, "{}..={}", start, end)
                } else {
                    write!(f, "{}..{}", start, end)
                }
            }
            Value::Struct { .. } => write!(f, "<struct>"),
            Value::Enum { .. } => write!(f, "<enum>"),
            Value::Map(entries) => {
                write!(f, "{{")?;
                for (i, (k, v)) in entries.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}: {}", k, v)?;
                }
                write!(f, "}}")
            }
            Value::Set(items) => {
                write!(f, "#{{")?;
                for (i, it) in items.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", it)?;
                }
                write!(f, "}}")
            }
            Value::Function(_) | Value::Closure { .. } => write!(f, "<function>"),
            Value::Ref { .. } => write!(f, "<ref>"),
            Value::Future { .. } => write!(f, "<future>"),
            Value::Unit => write!(f, "()"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct RuntimeError {
    pub message: String,
    pub span: Span,
}

enum Flow {
    Value(Value),
    Return(Value),
    Break,
    Continue,
}

pub fn interpret_main<'a>(
    program: &'a Program,
    resolution: &'a ResolutionMap,
    interner: &'a StringInterner,
    main_sym: Symbol,
    output: &mut dyn Write,
) -> Result<Value, RuntimeError> {
    interpret_function(program, resolution, interner, main_sym, output)
}

pub fn interpret_function<'a>(
    program: &'a Program,
    resolution: &'a ResolutionMap,
    interner: &'a StringInterner,
    fn_sym: Symbol,
    output: &mut dyn Write,
) -> Result<Value, RuntimeError> {
    let mut fn_map = HashMap::new();
    for item in &program.items {
        match item {
            Item::Function(func) => {
                if let Some(&def_id) = resolution.node_to_def.get(&func.id) {
                    fn_map.insert(def_id, func);
                }
            }
            Item::Impl(imp) => {
                for method in &imp.methods {
                    if let Some(&def_id) = resolution.node_to_def.get(&method.id) {
                        fn_map.insert(def_id, method);
                    }
                }
            }
            Item::Import(imp) => {
                for sub in &imp.items {
                    if let Item::Function(f) = sub
                        && let Some(&def_id) = resolution.node_to_def.get(&f.id)
                    {
                        fn_map.insert(def_id, f);
                    }
                }
            }
            _ => {}
        }
    }
    for func in fn_map.values().copied().collect::<Vec<_>>() {
        let mut nested = Vec::new();
        crate::ast::collect_nested_fns(&func.body, &mut nested);
        for decl in nested {
            if let Some(&def_id) = resolution.node_to_def.get(&decl.id) {
                fn_map.insert(def_id, decl);
            }
        }
    }

    let fn_def = resolution
        .functions_by_name
        .get(&fn_sym)
        .copied()
        .ok_or_else(|| RuntimeError {
            message: format!("function `{}` not found", interner.resolve(fn_sym)),
            span: Span::new(crate::source::FileId(0), 0, 0),
        })?;
    let target_fn = fn_map[&fn_def];
    let fn_map_ref = &fn_map;
    std::thread::scope(|scope| {
        let shared = Arc::new(SharedRuntime {
            next_id: AtomicI64::new(1),
            tasks: Mutex::new(HashMap::new()),
            futures: Mutex::new(HashMap::new()),
            maps: Mutex::new(HashMap::new()),
            sockets: Mutex::new(HashMap::new()),
            listeners: Mutex::new(HashMap::new()),
            boxes: Mutex::new(HashMap::new()),
            rcs: Mutex::new(HashMap::new()),
            chans: Mutex::new(HashMap::new()),
            mutexes: Mutex::new(HashMap::new()),
            child_output: Arc::new(Mutex::new(Vec::new())),
        });
        let mut interp = Interpreter {
            functions: fn_map_ref,
            resolution,
            interner,
            frames: Vec::new(),
            shared: Arc::clone(&shared),
            scope,
            output: InterpOut::Direct(output),
        };
        let res = interp.call_function(target_fn, Vec::new(), target_fn.span);
        interp.flush_child_output();
        res
    })
}

enum InterpOut<'w> {
    Direct(&'w mut dyn Write),
    Buffered(Arc<Mutex<Vec<u8>>>),
}

impl Write for InterpOut<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            InterpOut::Direct(w) => w.write(buf),
            InterpOut::Buffered(b) => {
                b.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            InterpOut::Direct(w) => w.flush(),
            InterpOut::Buffered(_) => Ok(()),
        }
    }
}

type SharedChan = Arc<(Mutex<VecDeque<i64>>, Condvar)>;
type SharedMutex = Arc<(Mutex<(bool, i64)>, Condvar)>;

struct SharedRuntime<'scope> {
    next_id: AtomicI64,
    tasks: Mutex<HashMap<i64, std::thread::ScopedJoinHandle<'scope, Result<Value, RuntimeError>>>>,
    futures:
        Mutex<HashMap<i64, std::thread::ScopedJoinHandle<'scope, Result<Value, RuntimeError>>>>,
    maps: Mutex<HashMap<i64, HashMap<String, i64>>>,
    sockets: Mutex<HashMap<i64, std::net::TcpStream>>,
    listeners: Mutex<HashMap<i64, std::net::TcpListener>>,
    boxes: Mutex<HashMap<i64, i64>>,
    rcs: Mutex<HashMap<i64, (i64, i64)>>,
    chans: Mutex<HashMap<i64, SharedChan>>,
    mutexes: Mutex<HashMap<i64, SharedMutex>>,
    child_output: Arc<Mutex<Vec<u8>>>,
}

struct Interpreter<'a, 'w, 'scope> {
    functions: &'a HashMap<DefId, &'a FnDecl>,
    resolution: &'a ResolutionMap,
    interner: &'a StringInterner,
    frames: Vec<HashMap<DefId, Value>>,
    shared: Arc<SharedRuntime<'scope>>,
    scope: &'scope std::thread::Scope<'scope, 'a>,
    output: InterpOut<'w>,
}

impl<'a, 'w, 'scope> Interpreter<'a, 'w, 'scope> {
    fn alloc_id(&self) -> i64 {
        self.shared.next_id.fetch_add(1, Ordering::Relaxed)
    }

    fn flush_child_output(&mut self) {
        if let InterpOut::Direct(ref mut w) = self.output {
            let buf = std::mem::take(&mut *self.shared.child_output.lock().unwrap());
            if !buf.is_empty() {
                let _ = w.write_all(&buf);
            }
        }
    }
    fn current_frame_mut(&mut self) -> &mut HashMap<DefId, Value> {
        self.frames.last_mut().expect("active call frame")
    }

    fn call_function(
        &mut self,
        func: &'a FnDecl,
        args: Vec<Value>,
        call_span: Span,
    ) -> Result<Value, RuntimeError> {
        let (ret, _) = self.call_function_with_frame(func, args, call_span)?;
        Ok(ret)
    }

    fn call_function_with_frame(
        &mut self,
        func: &'a FnDecl,
        args: Vec<Value>,
        call_span: Span,
    ) -> Result<(Value, HashMap<DefId, Value>), RuntimeError> {
        if self.frames.len() >= MAX_CALL_DEPTH {
            return Err(RuntimeError {
                message: format!("maximum recursion depth ({}) exceeded", MAX_CALL_DEPTH),
                span: call_span,
            });
        }
        let mut frame = HashMap::new();
        for (param, val) in func.params.iter().zip(args) {
            if let Some(&def_id) = self.resolution.node_to_def.get(&param.id) {
                frame.insert(def_id, val);
            }
        }
        self.frames.push(frame);
        let res = self.eval_block(&func.body);
        let popped = self.frames.pop().expect("active frame");
        let ret_val = match res? {
            Flow::Value(v) | Flow::Return(v) => v,
            Flow::Break | Flow::Continue => Value::Unit,
        };
        Ok((ret_val, popped))
    }

    fn eval_block(&mut self, block: &Block) -> Result<Flow, RuntimeError> {
        let mut drop_vars: Vec<(DefId, DefId, Span)> = Vec::new();
        for stmt in &block.stmts {
            match self.eval_stmt(stmt)? {
                Flow::Value(_) => {
                    if let Stmt::VarDecl { id, span, .. } = stmt
                        && let Some(&var_def) = self.resolution.node_to_def.get(id)
                        && let Some(Value::Struct { def_id, .. }) =
                            self.frames.last().and_then(|f| f.get(&var_def))
                    {
                        let sdef = *def_id;
                        if let Some(&drop_def) = self.resolution.drop_impls.get(&sdef) {
                            drop_vars.push((var_def, drop_def, *span));
                        }
                    }
                }
                other @ (Flow::Return(_) | Flow::Break | Flow::Continue) => {
                    self.run_drops(&drop_vars)?;
                    return Ok(other);
                }
            }
        }
        let res = if let Some(tail) = &block.tail {
            self.eval_expr(tail)?
        } else {
            Flow::Value(Value::Unit)
        };
        self.run_drops(&drop_vars)?;
        Ok(res)
    }

    fn deref_frame(
        &self,
        frame_idx: usize,
        def_id: DefId,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        self.frames
            .get(frame_idx)
            .and_then(|frame| frame.get(&def_id))
            .cloned()
            .ok_or_else(|| RuntimeError {
                message: "use of dangling reference (target frame already returned)".into(),
                span,
            })
    }

    fn run_drops(&mut self, drop_vars: &[(DefId, DefId, Span)]) -> Result<(), RuntimeError> {
        for &(var_def, drop_def, span) in drop_vars.iter().rev() {
            if let Some(val) = self.current_frame_mut().get(&var_def).cloned()
                && let Some(&func) = self.functions.get(&drop_def)
            {
                let _ = self.call_function(func, vec![val], span)?;
            }
        }
        Ok(())
    }

    fn eval_stmt(&mut self, stmt: &Stmt) -> Result<Flow, RuntimeError> {
        match stmt {
            Stmt::VarDecl { id, init, .. } => {
                let val = match self.eval_expr(init)? {
                    Flow::Value(v) => v,
                    other => return Ok(other),
                };
                if let Some(&def_id) = self.resolution.node_to_def.get(id) {
                    self.current_frame_mut().insert(def_id, val);
                }
                Ok(Flow::Value(Value::Unit))
            }
            Stmt::TupleDecl { bindings, init, .. } => {
                let val = match self.eval_expr(init)? {
                    Flow::Value(v) => v,
                    other => return Ok(other),
                };
                if let Value::Tuple(elems) = val {
                    for (b, elem) in bindings.iter().zip(elems) {
                        if let Some(&def_id) = self.resolution.node_to_def.get(&b.id) {
                            self.current_frame_mut().insert(def_id, elem);
                        }
                    }
                }
                Ok(Flow::Value(Value::Unit))
            }
            Stmt::Return { value, .. } => {
                let val = if let Some(expr) = value {
                    match self.eval_expr(expr)? {
                        Flow::Value(v) => v,
                        other => return Ok(other),
                    }
                } else {
                    Value::Unit
                };
                Ok(Flow::Return(val))
            }
            Stmt::Break { .. } => Ok(Flow::Break),
            Stmt::Continue { .. } => Ok(Flow::Continue),
            Stmt::While { cond, body, .. } => {
                loop {
                    let c = match self.eval_expr(cond)? {
                        Flow::Value(Value::Bool(b)) => b,
                        Flow::Value(_) => unreachable!("typechecked Bool"),
                        other => return Ok(other),
                    };
                    if !c {
                        break;
                    }
                    match self.eval_block(body)? {
                        Flow::Value(_) | Flow::Continue => {}
                        Flow::Break => break,
                        ret @ Flow::Return(_) => return Ok(ret),
                    }
                }
                Ok(Flow::Value(Value::Unit))
            }
            Stmt::Loop { body, .. } => {
                loop {
                    match self.eval_block(body)? {
                        Flow::Value(_) | Flow::Continue => {}
                        Flow::Break => break,
                        ret @ Flow::Return(_) => return Ok(ret),
                    }
                }
                Ok(Flow::Value(Value::Unit))
            }
            Stmt::For {
                var_id, iter, body, ..
            } => {
                let iter_val = match self.eval_expr(iter)? {
                    Flow::Value(v) => v,
                    other => return Ok(other),
                };
                let items: Vec<Value> = match iter_val {
                    Value::Range {
                        start,
                        end,
                        inclusive,
                    } => {
                        if inclusive {
                            (start..=end).map(Value::Int).collect()
                        } else {
                            (start..end).map(Value::Int).collect()
                        }
                    }
                    Value::Array(elems) => elems,
                    Value::Set(elems) => elems,
                    _ => unreachable!("typechecked iterable"),
                };
                let def_id = self.resolution.node_to_def[var_id];
                for item in items {
                    self.current_frame_mut().insert(def_id, item);
                    match self.eval_block(body)? {
                        Flow::Value(_) | Flow::Continue => {}
                        Flow::Break => break,
                        ret @ Flow::Return(_) => return Ok(ret),
                    }
                }
                Ok(Flow::Value(Value::Unit))
            }
            Stmt::Expr { expr, .. } => self.eval_expr(expr),
            Stmt::FnDecl { .. } => Ok(Flow::Value(Value::Unit)),
        }
    }

    fn eval_expr(&mut self, expr: &Expr) -> Result<Flow, RuntimeError> {
        match &expr.kind {
            ExprKind::Literal(lit) => Ok(Flow::Value(literal_to_value(lit))),
            ExprKind::Var(_) => {
                let def_id = self.resolution.node_to_def[&expr.id];
                let def_info = self.resolution.def(def_id);
                if def_info.kind == DefKind::Function {
                    return Ok(Flow::Value(Value::Function(def_id)));
                }
                if def_info.kind == DefKind::EnumVariant
                    && let Some(&(enum_def, _)) =
                        self.resolution.prelude_variants.get(&def_info.name)
                {
                    return Ok(Flow::Value(Value::Enum {
                        def_id: enum_def,
                        variant: def_info.name,
                        fields: Vec::new(),
                    }));
                }
                let val = self
                    .frames
                    .last()
                    .and_then(|f| f.get(&def_id))
                    .cloned()
                    .ok_or_else(|| RuntimeError {
                        message: "uninitialized variable".into(),
                        span: expr.span,
                    })?;
                Ok(Flow::Value(val))
            }
            ExprKind::Closure { params, body } => {
                let p_defs: Vec<DefId> = params
                    .iter()
                    .filter_map(|p| self.resolution.node_to_def.get(&p.id).copied())
                    .collect();
                let env = self.frames.last().cloned().unwrap_or_default();
                Ok(Flow::Value(Value::Closure {
                    params: p_defs,
                    body: body.clone(),
                    env,
                }))
            }
            ExprKind::Pipe { lhs, rhs } => {
                let lhs_val = match self.eval_expr(lhs)? {
                    Flow::Value(v) => v,
                    other => return Ok(other),
                };
                if let ExprKind::Call { callee, args } = &rhs.kind {
                    let mut eval_args = Vec::with_capacity(1 + args.len());
                    eval_args.push(lhs_val);
                    for a in args {
                        match self.eval_expr(a)? {
                            Flow::Value(v) => eval_args.push(v),
                            other => return Ok(other),
                        }
                    }
                    let callee_val = match self.eval_expr(callee)? {
                        Flow::Value(v) => v,
                        other => return Ok(other),
                    };
                    let ret = self.invoke_value(callee_val, eval_args, expr.span)?;
                    Ok(Flow::Value(ret))
                } else {
                    let callee_val = match self.eval_expr(rhs)? {
                        Flow::Value(v) => v,
                        other => return Ok(other),
                    };
                    let ret = self.invoke_value(callee_val, vec![lhs_val], expr.span)?;
                    Ok(Flow::Value(ret))
                }
            }
            ExprKind::StringInterp(parts) => {
                let mut out = String::new();
                for part in parts {
                    match part {
                        InterpPart::Literal(s) => out.push_str(s),
                        InterpPart::Expr(e) => match self.eval_expr(e)? {
                            Flow::Value(v) => out.push_str(&v.to_string()),
                            other => return Ok(other),
                        },
                    }
                }
                Ok(Flow::Value(Value::String(out)))
            }
            ExprKind::Cast { expr: inner, ty } => {
                let val = match self.eval_expr(inner)? {
                    Flow::Value(v) => v,
                    other => return Ok(other),
                };
                let target_name = match ty {
                    crate::ast::TypeExpr::Named { name, .. } => self.interner.resolve(*name),
                    _ => "",
                };
                let res = match (val, target_name) {
                    (Value::Int(i), "Float") => Value::Float(i as f64),
                    (Value::Float(f), "Int") => Value::Int(f as i64),
                    (Value::Int(i), "Char") => {
                        let ch = char::from_u32(i as u32).ok_or_else(|| RuntimeError {
                            message: format!("invalid Unicode scalar value `{}` in `as Char`", i),
                            span: expr.span,
                        })?;
                        Value::Char(ch)
                    }
                    (Value::Char(c), "Int") => Value::Int(c as i64),
                    (Value::Bool(b), "Int") => Value::Int(if b { 1 } else { 0 }),
                    (v, _) => v,
                };
                Ok(Flow::Value(res))
            }
            ExprKind::Try(inner) => {
                let val = match self.eval_expr(inner)? {
                    Flow::Value(v) => v,
                    other => return Ok(other),
                };
                if let Value::Enum {
                    variant,
                    ref fields,
                    ..
                } = val
                {
                    let vname = self.interner.resolve(variant);
                    if (vname == "Ok" || vname == "Some") && !fields.is_empty() {
                        return Ok(Flow::Value(fields[0].clone()));
                    }
                    if vname == "Err" || vname == "None" {
                        return Ok(Flow::Return(val));
                    }
                }
                Err(RuntimeError {
                    message: "invalid value for `?` operator".into(),
                    span: expr.span,
                })
            }
            ExprKind::Unary { op, expr: inner } => {
                match op {
                    UnaryOp::Ref | UnaryOp::RefMut => {
                        if let ExprKind::Var(_) = inner.kind
                            && let Some(&def_id) = self.resolution.node_to_def.get(&inner.id)
                        {
                            let frame_idx = self
                                .frames
                                .iter()
                                .rposition(|f| f.contains_key(&def_id))
                                .unwrap_or(self.frames.len() - 1);
                            return Ok(Flow::Value(Value::Ref { frame_idx, def_id }));
                        }
                        return self.eval_expr(inner);
                    }
                    UnaryOp::Deref => {
                        let val = match self.eval_expr(inner)? {
                            Flow::Value(v) => v,
                            other => return Ok(other),
                        };
                        let Value::Ref { frame_idx, def_id } = val else {
                            unreachable!("typechecked deref");
                        };
                        return Ok(Flow::Value(self.deref_frame(frame_idx, def_id, expr.span)?));
                    }
                    UnaryOp::Neg | UnaryOp::Not => {}
                }
                let val = match self.eval_expr(inner)? {
                    Flow::Value(v) => v,
                    other => return Ok(other),
                };
                match (op, val) {
                    (UnaryOp::Neg, Value::Int(i)) => i
                        .checked_neg()
                        .map(|n| Flow::Value(Value::Int(n)))
                        .ok_or_else(|| RuntimeError {
                            message: "integer overflow on negation".into(),
                            span: expr.span,
                        }),
                    (UnaryOp::Neg, Value::Float(f)) => Ok(Flow::Value(Value::Float(-f))),
                    (UnaryOp::Not, Value::Bool(b)) => Ok(Flow::Value(Value::Bool(!b))),
                    _ => unreachable!("typechecked unary op"),
                }
            }
            ExprKind::Binary { op, lhs, rhs } => self.eval_binary(*op, lhs, rhs, expr.span),
            ExprKind::Assign { op, target, value } => {
                let rhs_val = match self.eval_expr(value)? {
                    Flow::Value(v) => v,
                    other => return Ok(other),
                };
                self.assign_place(target, *op, rhs_val, expr.span)
            }
            ExprKind::ArrayLit(elems) => {
                let mut vals = Vec::with_capacity(elems.len());
                for e in elems {
                    match self.eval_expr(e)? {
                        Flow::Value(v) => vals.push(v),
                        other => return Ok(other),
                    }
                }
                Ok(Flow::Value(Value::Array(vals)))
            }
            ExprKind::TupleLit(elems) => {
                let mut vals = Vec::with_capacity(elems.len());
                for e in elems {
                    match self.eval_expr(e)? {
                        Flow::Value(v) => vals.push(v),
                        other => return Ok(other),
                    }
                }
                Ok(Flow::Value(Value::Tuple(vals)))
            }
            ExprKind::MapLit(pairs) => {
                let mut entries: Vec<(Value, Value)> = Vec::with_capacity(pairs.len());
                for (ke, ve) in pairs {
                    let k = match self.eval_expr(ke)? {
                        Flow::Value(v) => v,
                        other => return Ok(other),
                    };
                    let v = match self.eval_expr(ve)? {
                        Flow::Value(v) => v,
                        other => return Ok(other),
                    };
                    if let Some(pos) = entries.iter().position(|(ek, _)| ek == &k) {
                        entries[pos].1 = v;
                    } else {
                        entries.push((k, v));
                    }
                }
                Ok(Flow::Value(Value::Map(entries)))
            }
            ExprKind::SetLit(elems) => {
                let mut items: Vec<Value> = Vec::with_capacity(elems.len());
                for e in elems {
                    let v = match self.eval_expr(e)? {
                        Flow::Value(v) => v,
                        other => return Ok(other),
                    };
                    if !items.contains(&v) {
                        items.push(v);
                    }
                }
                Ok(Flow::Value(Value::Set(items)))
            }
            ExprKind::Index { target, index } => {
                let tval = match self.eval_expr(target)? {
                    Flow::Value(v) => v,
                    other => return Ok(other),
                };
                let ival = match self.eval_expr(index)? {
                    Flow::Value(Value::Int(i)) => i,
                    Flow::Value(_) => unreachable!("typechecked Int"),
                    other => return Ok(other),
                };
                let Value::Array(items) = tval else {
                    unreachable!("typechecked Array");
                };
                if ival < 0 || (ival as usize) >= items.len() {
                    return Err(RuntimeError {
                        message: format!(
                            "index out of bounds: index is {} but length is {}",
                            ival,
                            items.len()
                        ),
                        span: expr.span,
                    });
                }
                Ok(Flow::Value(items[ival as usize].clone()))
            }
            ExprKind::TupleIndex { target, index, .. } => {
                let tval = match self.eval_expr(target)? {
                    Flow::Value(v) => v,
                    other => return Ok(other),
                };
                let Value::Tuple(items) = tval else {
                    unreachable!("typechecked Tuple");
                };
                Ok(Flow::Value(items[*index].clone()))
            }
            ExprKind::StructLit { fields, .. } => {
                let def_id = self.resolution.node_to_def[&expr.id];
                let mut map = HashMap::new();
                for f in fields {
                    let v = match self.eval_expr(&f.value)? {
                        Flow::Value(v) => v,
                        other => return Ok(other),
                    };
                    map.insert(f.name, v);
                }
                Ok(Flow::Value(Value::Struct {
                    def_id,
                    fields: map,
                }))
            }
            ExprKind::FieldAccess { object, field, .. } => {
                // Enum unit variant construction: `Status.Pending`
                if let ExprKind::Var(_) = object.kind
                    && let Some(&def_id) = self.resolution.node_to_def.get(&object.id)
                    && self.resolution.def(def_id).kind == DefKind::Enum
                {
                    return Ok(Flow::Value(Value::Enum {
                        def_id,
                        variant: *field,
                        fields: Vec::new(),
                    }));
                }
                let mut obj_val = match self.eval_expr(object)? {
                    Flow::Value(v) => v,
                    other => return Ok(other),
                };
                while let Value::Ref { frame_idx, def_id } = obj_val {
                    obj_val = self.deref_frame(frame_idx, def_id, expr.span)?;
                }
                match obj_val {
                    Value::Struct { fields, .. } => Ok(Flow::Value(fields[field].clone())),
                    _ => unreachable!("typechecked field access"),
                }
            }
            ExprKind::Call { callee, args } => {
                // Check for Enum variant constructor call `Status.Failed("msg")` or method call `obj.method(args)`
                if let ExprKind::FieldAccess { object, field, .. } = &callee.kind {
                    if let ExprKind::Var(_) = object.kind
                        && let Some(&def_id) = self.resolution.node_to_def.get(&object.id)
                    {
                        if self.resolution.def(def_id).kind == DefKind::Module {
                            let (fn_def, _) = self.resolution.module_exports[&(def_id, *field)];
                            let mut eval_args = Vec::with_capacity(args.len());
                            for arg in args {
                                match self.eval_expr(arg)? {
                                    Flow::Value(v) => eval_args.push(v),
                                    other => return Ok(other),
                                }
                            }
                            if let DefKind::StdBuiltin { sig } = self.resolution.def(fn_def).kind {
                                let ret = self.eval_std_builtin(sig, eval_args, expr.span)?;
                                return Ok(Flow::Value(ret));
                            }
                            let func = self.functions[&fn_def];
                            let ret = self.call_function(func, eval_args, expr.span)?;
                            return Ok(Flow::Value(ret));
                        }
                        if Some(def_id) == self.resolution.map_def
                            && self.interner.resolve(*field) == "new"
                        {
                            return Ok(Flow::Value(Value::Map(Vec::new())));
                        }
                        if Some(def_id) == self.resolution.set_def {
                            let fname = self.interner.resolve(*field);
                            if fname == "new" {
                                return Ok(Flow::Value(Value::Set(Vec::new())));
                            }
                            if fname == "from" {
                                let arr_v = match self.eval_expr(&args[0])? {
                                    Flow::Value(v) => v,
                                    other => return Ok(other),
                                };
                                let mut items = Vec::new();
                                if let Value::Array(elems) = arr_v {
                                    for e in elems {
                                        if !items.contains(&e) {
                                            items.push(e);
                                        }
                                    }
                                }
                                return Ok(Flow::Value(Value::Set(items)));
                            }
                        }
                        if self.resolution.def(def_id).kind == DefKind::Enum {
                            let mut eval_args = Vec::with_capacity(args.len());
                            for arg in args {
                                match self.eval_expr(arg)? {
                                    Flow::Value(v) => eval_args.push(v),
                                    other => return Ok(other),
                                }
                            }
                            return Ok(Flow::Value(Value::Enum {
                                def_id,
                                variant: *field,
                                fields: eval_args,
                            }));
                        }
                    }

                    // Built-in Array / String / Map / Set / Primitive methods (skip if receiver is a user Struct/Enum)
                    let is_user_adt = if let ExprKind::Var(_) = object.kind
                        && let Some(&def_id) = self.resolution.node_to_def.get(&object.id)
                    {
                        matches!(
                            self.frames.last().and_then(|f| f.get(&def_id)),
                            Some(Value::Struct { .. } | Value::Enum { .. })
                        )
                    } else {
                        false
                    };
                    let method_name = self.interner.resolve(*field);
                    if !is_user_adt
                        && matches!(
                            method_name,
                            "len"
                                | "is_empty"
                                | "push"
                                | "pop"
                                | "to_float"
                                | "to_int"
                                | "to_string"
                                | "parse_int"
                                | "parse_float"
                                | "chars"
                                | "map"
                                | "filter"
                                | "reduce"
                                | "any"
                                | "all"
                                | "set"
                                | "insert"
                                | "add"
                                | "get"
                                | "has"
                                | "contains"
                                | "remove"
                                | "keys"
                                | "values"
                        )
                    {
                        let mut eval_args = Vec::with_capacity(args.len());
                        for arg in args {
                            match self.eval_expr(arg)? {
                                Flow::Value(v) => eval_args.push(v),
                                other => return Ok(other),
                            }
                        }
                        if method_name == "push" {
                            if let ExprKind::Var(_) = object.kind {
                                let def_id = self.resolution.node_to_def[&object.id];
                                if let Some(Value::Array(items)) =
                                    self.current_frame_mut().get_mut(&def_id)
                                {
                                    items.push(eval_args.into_iter().next().unwrap());
                                }
                            }
                            return Ok(Flow::Value(Value::Unit));
                        }
                        if matches!(method_name, "set" | "insert" | "add" | "remove")
                            && let ExprKind::Var(_) = object.kind
                        {
                            let def_id = self.resolution.node_to_def[&object.id];
                            match self.current_frame_mut().get_mut(&def_id) {
                                Some(Value::Map(entries)) => {
                                    if matches!(method_name, "set" | "insert") {
                                        let mut it = eval_args.into_iter();
                                        let k = it.next().unwrap();
                                        let v = it.next().unwrap();
                                        if let Some(pos) =
                                            entries.iter().position(|(ek, _)| ek == &k)
                                        {
                                            entries[pos].1 = v;
                                        } else {
                                            entries.push((k, v));
                                        }
                                        return Ok(Flow::Value(Value::Unit));
                                    }
                                    if method_name == "remove" {
                                        let k = eval_args.into_iter().next().unwrap();
                                        let removed = if let Some(pos) =
                                            entries.iter().position(|(ek, _)| ek == &k)
                                        {
                                            entries.remove(pos);
                                            true
                                        } else {
                                            false
                                        };
                                        return Ok(Flow::Value(Value::Bool(removed)));
                                    }
                                }
                                Some(Value::Set(items)) => {
                                    if matches!(method_name, "insert" | "add") {
                                        let v = eval_args.into_iter().next().unwrap();
                                        let inserted = if !items.contains(&v) {
                                            items.push(v);
                                            true
                                        } else {
                                            false
                                        };
                                        return Ok(Flow::Value(Value::Bool(inserted)));
                                    }
                                    if method_name == "remove" {
                                        let v = eval_args.into_iter().next().unwrap();
                                        let removed =
                                            if let Some(pos) = items.iter().position(|x| x == &v) {
                                                items.remove(pos);
                                                true
                                            } else {
                                                false
                                            };
                                        return Ok(Flow::Value(Value::Bool(removed)));
                                    }
                                }
                                _ => {}
                            }
                        }
                        if method_name == "pop" {
                            let opt_def = self.resolution.option_def.expect("Option");
                            let popped = if let ExprKind::Var(_) = object.kind {
                                let def_id = self.resolution.node_to_def[&object.id];
                                if let Some(Value::Array(items)) =
                                    self.current_frame_mut().get_mut(&def_id)
                                {
                                    items.pop()
                                } else {
                                    None
                                }
                            } else {
                                None
                            };
                            return Ok(Flow::Value(match popped {
                                Some(v) => Value::Enum {
                                    def_id: opt_def,
                                    variant: self.prelude_variant(opt_def, "Some"),
                                    fields: vec![v],
                                },
                                None => Value::Enum {
                                    def_id: opt_def,
                                    variant: self.prelude_variant(opt_def, "None"),
                                    fields: Vec::new(),
                                },
                            }));
                        }
                        let obj_val = match self.eval_expr(object)? {
                            Flow::Value(v) => v,
                            other => return Ok(other),
                        };
                        let res = match (method_name, obj_val) {
                            ("len", Value::Array(items)) => Value::Int(items.len() as i64),
                            ("len", Value::String(s)) => Value::Int(s.chars().count() as i64),
                            ("len", Value::Map(entries)) => Value::Int(entries.len() as i64),
                            ("len", Value::Set(items)) => Value::Int(items.len() as i64),
                            ("is_empty", Value::Array(items)) => Value::Bool(items.is_empty()),
                            ("is_empty", Value::String(s)) => Value::Bool(s.is_empty()),
                            ("is_empty", Value::Map(entries)) => Value::Bool(entries.is_empty()),
                            ("is_empty", Value::Set(items)) => Value::Bool(items.is_empty()),
                            ("get", Value::Map(entries)) => {
                                let k = eval_args.into_iter().next().unwrap();
                                let opt_def = self.resolution.option_def.expect("Option");
                                match entries.iter().find(|(ek, _)| ek == &k) {
                                    Some((_, v)) => Value::Enum {
                                        def_id: opt_def,
                                        variant: self.prelude_variant(opt_def, "Some"),
                                        fields: vec![v.clone()],
                                    },
                                    None => Value::Enum {
                                        def_id: opt_def,
                                        variant: self.prelude_variant(opt_def, "None"),
                                        fields: Vec::new(),
                                    },
                                }
                            }
                            ("has" | "contains", Value::Map(entries)) => {
                                let k = eval_args.into_iter().next().unwrap();
                                Value::Bool(entries.iter().any(|(ek, _)| ek == &k))
                            }
                            ("keys", Value::Map(entries)) => {
                                Value::Array(entries.into_iter().map(|(k, _)| k).collect())
                            }
                            ("has" | "contains", Value::Set(items)) => {
                                let v = eval_args.into_iter().next().unwrap();
                                Value::Bool(items.contains(&v))
                            }
                            ("values", Value::Set(items)) => Value::Array(items),
                            ("to_float", Value::Int(i)) => Value::Float(i as f64),
                            ("to_int", Value::Float(f)) => Value::Int(f as i64),
                            ("to_int", Value::Bool(b)) => Value::Int(if b { 1 } else { 0 }),
                            ("to_int", Value::Char(c)) => Value::Int(c as i64),
                            ("to_string", v) => Value::String(v.to_string()),
                            ("chars", Value::String(s)) => {
                                Value::Array(s.chars().map(Value::Char).collect())
                            }
                            ("map", Value::Array(items)) => {
                                let func = eval_args.into_iter().next().unwrap();
                                let mut out = Vec::with_capacity(items.len());
                                for item in items {
                                    out.push(self.invoke_value(
                                        func.clone(),
                                        vec![item],
                                        expr.span,
                                    )?);
                                }
                                Value::Array(out)
                            }
                            ("filter", Value::Array(items)) => {
                                let func = eval_args.into_iter().next().unwrap();
                                let mut out = Vec::new();
                                for item in items {
                                    if let Value::Bool(true) = self.invoke_value(
                                        func.clone(),
                                        vec![item.clone()],
                                        expr.span,
                                    )? {
                                        out.push(item);
                                    }
                                }
                                Value::Array(out)
                            }
                            ("reduce", Value::Array(items)) => {
                                let mut it = eval_args.into_iter();
                                let mut acc = it.next().unwrap();
                                let func = it.next().unwrap();
                                for item in items {
                                    acc = self.invoke_value(
                                        func.clone(),
                                        vec![acc, item],
                                        expr.span,
                                    )?;
                                }
                                acc
                            }
                            ("any", Value::Array(items)) => {
                                let func = eval_args.into_iter().next().unwrap();
                                let mut found = false;
                                for item in items {
                                    if let Value::Bool(true) =
                                        self.invoke_value(func.clone(), vec![item], expr.span)?
                                    {
                                        found = true;
                                        break;
                                    }
                                }
                                Value::Bool(found)
                            }
                            ("all", Value::Array(items)) => {
                                let func = eval_args.into_iter().next().unwrap();
                                let mut ok = true;
                                for item in items {
                                    if let Value::Bool(false) =
                                        self.invoke_value(func.clone(), vec![item], expr.span)?
                                    {
                                        ok = false;
                                        break;
                                    }
                                }
                                Value::Bool(ok)
                            }
                            ("parse_int", Value::String(s)) => {
                                let opt_def = self.resolution.option_def.expect("Option");
                                match s.trim().parse::<i64>() {
                                    Ok(n) => Value::Enum {
                                        def_id: opt_def,
                                        variant: self.prelude_variant(opt_def, "Some"),
                                        fields: vec![Value::Int(n)],
                                    },
                                    Err(_) => Value::Enum {
                                        def_id: opt_def,
                                        variant: self.prelude_variant(opt_def, "None"),
                                        fields: Vec::new(),
                                    },
                                }
                            }
                            ("parse_float", Value::String(s)) => {
                                let opt_def = self.resolution.option_def.expect("Option");
                                match s.trim().parse::<f64>() {
                                    Ok(f) => Value::Enum {
                                        def_id: opt_def,
                                        variant: self.prelude_variant(opt_def, "Some"),
                                        fields: vec![Value::Float(f)],
                                    },
                                    Err(_) => Value::Enum {
                                        def_id: opt_def,
                                        variant: self.prelude_variant(opt_def, "None"),
                                        fields: Vec::new(),
                                    },
                                }
                            }
                            _ => unreachable!("typechecked built-in method"),
                        };
                        return Ok(Flow::Value(res));
                    }

                    // Method call: evaluate receiver + args
                    let obj_val = match self.eval_expr(object)? {
                        Flow::Value(v) => v,
                        other => return Ok(other),
                    };
                    let type_def = match &obj_val {
                        Value::Struct { def_id, .. } | Value::Enum { def_id, .. } => *def_id,
                        _ => unreachable!("typechecked method receiver"),
                    };
                    let mut eval_args = Vec::with_capacity(args.len() + 1);
                    eval_args.push(obj_val);
                    for arg in args {
                        match self.eval_expr(arg)? {
                            Flow::Value(v) => eval_args.push(v),
                            other => return Ok(other),
                        }
                    }
                    let method_def = self.resolution.methods[&(type_def, *field)];
                    let func = self.functions[&method_def];
                    let ret = self.call_function(func, eval_args, expr.span)?;
                    return Ok(Flow::Value(ret));
                }

                let mut eval_args = Vec::with_capacity(args.len());
                for arg in args {
                    match self.eval_expr(arg)? {
                        Flow::Value(v) => eval_args.push(v),
                        other => return Ok(other),
                    }
                }
                if let ExprKind::Var(_) = callee.kind {
                    let def_id = self.resolution.node_to_def[&callee.id];
                    match self.resolution.def(def_id).kind {
                        DefKind::BuiltinPrint => {
                            if let Some(val) = eval_args.first() {
                                writeln!(self.output, "{}", val).map_err(|e| RuntimeError {
                                    message: format!("I/O error in print: {}", e),
                                    span: expr.span,
                                })?;
                            }
                            return Ok(Flow::Value(Value::Unit));
                        }
                        DefKind::BuiltinAssert => {
                            if let Some(Value::Bool(false)) = eval_args.first() {
                                return Err(RuntimeError {
                                    message: "assertion failed".into(),
                                    span: expr.span,
                                });
                            }
                            return Ok(Flow::Value(Value::Unit));
                        }
                        DefKind::BuiltinPanic => {
                            let msg = match eval_args.first() {
                                Some(Value::String(s)) => s.clone(),
                                _ => "explicit panic".into(),
                            };
                            return Err(RuntimeError {
                                message: format!("panic: {}", msg),
                                span: expr.span,
                            });
                        }
                        DefKind::EnumVariant => {
                            let vname = self.resolution.def(def_id).name;
                            if let Some(&(enum_def, _)) =
                                self.resolution.prelude_variants.get(&vname)
                            {
                                return Ok(Flow::Value(Value::Enum {
                                    def_id: enum_def,
                                    variant: vname,
                                    fields: eval_args,
                                }));
                            }
                        }
                        _ => {}
                    }
                }
                let callee_val = match self.eval_expr(callee)? {
                    Flow::Value(v) => v,
                    other => return Ok(other),
                };
                if let Value::Function(fn_def) = callee_val {
                    let func = self.functions[&fn_def];
                    let (ret, popped_frame) =
                        self.call_function_with_frame(func, eval_args, expr.span)?;
                    // Copy-back `mut` parameters to caller's variables
                    for (param, arg_expr) in func.params.iter().zip(args.iter()) {
                        if param.mode == ParamMode::Mut
                            && let ExprKind::Var(_) = arg_expr.kind
                            && let Some(&caller_def) = self.resolution.node_to_def.get(&arg_expr.id)
                            && let Some(&param_def) = self.resolution.node_to_def.get(&param.id)
                            && let Some(updated_val) = popped_frame.get(&param_def)
                        {
                            self.current_frame_mut()
                                .insert(caller_def, updated_val.clone());
                        }
                    }
                    return Ok(Flow::Value(ret));
                }
                let ret = self.invoke_value(callee_val, eval_args, expr.span)?;
                Ok(Flow::Value(ret))
            }
            ExprKind::Match { scrutinee, arms } => {
                let scr_val = match self.eval_expr(scrutinee)? {
                    Flow::Value(v) => v,
                    other => return Ok(other),
                };
                for arm in arms {
                    let mut bindings = Vec::new();
                    if self.match_pattern(&arm.pattern, &scr_val, &mut bindings) {
                        for (def_id, val) in bindings {
                            self.current_frame_mut().insert(def_id, val);
                        }
                        return self.eval_expr(&arm.body);
                    }
                }
                Err(RuntimeError {
                    message: "non-exhaustive match at runtime".into(),
                    span: expr.span,
                })
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let c = match self.eval_expr(cond)? {
                    Flow::Value(Value::Bool(b)) => b,
                    Flow::Value(_) => unreachable!("typechecked Bool"),
                    other => return Ok(other),
                };
                if c {
                    self.eval_block(then_block)
                } else if let Some(eb) = else_branch {
                    match eb {
                        ElseBranch::Block(b) => self.eval_block(b),
                        ElseBranch::If(e) => self.eval_expr(e),
                    }
                } else {
                    Ok(Flow::Value(Value::Unit))
                }
            }
            ExprKind::IfLet {
                pattern,
                expr: scrutinee,
                then_block,
                else_branch,
            } => {
                let scr = match self.eval_expr(scrutinee)? {
                    Flow::Value(v) => v,
                    other => return Ok(other),
                };
                let mut bindings = Vec::new();
                if self.match_pattern(pattern, &scr, &mut bindings) {
                    self.frames.push(HashMap::new());
                    for (did, bval) in bindings {
                        if let Some(frame) = self.frames.last_mut() {
                            frame.insert(did, bval);
                        }
                    }
                    let res = self.eval_block(then_block);
                    self.frames.pop();
                    res
                } else if let Some(eb) = else_branch {
                    match eb {
                        ElseBranch::Block(b) => self.eval_block(b),
                        ElseBranch::If(e) => self.eval_expr(e),
                    }
                } else {
                    Ok(Flow::Value(Value::Unit))
                }
            }
            ExprKind::Unsafe(b) => self.eval_block(b),
            ExprKind::Async(b) => {
                let env = self.frames.last().cloned().unwrap_or_default();
                let block = b.clone();
                let id = self.alloc_id();
                let functions = self.functions;
                let resolution = self.resolution;
                let interner = self.interner;
                let shared = Arc::clone(&self.shared);
                let scope = self.scope;
                let handle = self.scope.spawn(move || {
                    let out_buf = Arc::clone(&shared.child_output);
                    let mut child = Interpreter {
                        functions,
                        resolution,
                        interner,
                        frames: vec![env],
                        shared,
                        scope,
                        output: InterpOut::Buffered(out_buf),
                    };
                    match child.eval_block(&block)? {
                        Flow::Value(v) | Flow::Return(v) => Ok(v),
                        Flow::Break | Flow::Continue => Ok(Value::Unit),
                    }
                });
                self.shared.futures.lock().unwrap().insert(id, handle);
                Ok(Flow::Value(Value::Future(id)))
            }
            ExprKind::Await(inner) => {
                let fval = match self.eval_expr(inner)? {
                    Flow::Value(v) => v,
                    other => return Ok(other),
                };
                match fval {
                    Value::Future(id) => {
                        let handle = self.shared.futures.lock().unwrap().remove(&id);
                        let Some(h) = handle else {
                            return Err(RuntimeError {
                                message: format!("invalid future handle `{}`", id),
                                span: expr.span,
                            });
                        };
                        let val = h.join().map_err(|_| RuntimeError {
                            message: "async task panicked".into(),
                            span: expr.span,
                        })??;
                        self.flush_child_output();
                        Ok(Flow::Value(val))
                    }
                    _ => unreachable!("typechecked Future"),
                }
            }
            ExprKind::Block(b) => self.eval_block(b),
        }
    }

    fn prelude_variant(&self, enum_def: DefId, vname: &str) -> Symbol {
        self.resolution
            .prelude_variants
            .iter()
            .find(|(sym, (ed, _))| *ed == enum_def && self.interner.resolve(**sym) == vname)
            .map(|(sym, _)| *sym)
            .expect("prelude variant exists")
    }

    fn eval_std_builtin(
        &mut self,
        sig: &StdFnSig,
        args: Vec<Value>,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        match (sig.module, sig.name) {
            ("math", "abs") => match args[0] {
                Value::Int(x) => x.checked_abs().map(Value::Int).ok_or_else(|| RuntimeError {
                    message: "integer overflow in std.math.abs".into(),
                    span,
                }),
                _ => unreachable!(),
            },
            ("math", "abs_f") => match args[0] {
                Value::Float(x) => Ok(Value::Float(x.abs())),
                _ => unreachable!(),
            },
            ("math", "min") => match (&args[0], &args[1]) {
                (Value::Int(a), Value::Int(b)) => Ok(Value::Int((*a).min(*b))),
                _ => unreachable!(),
            },
            ("math", "max") => match (&args[0], &args[1]) {
                (Value::Int(a), Value::Int(b)) => Ok(Value::Int((*a).max(*b))),
                _ => unreachable!(),
            },
            ("math", "clamp") => match (&args[0], &args[1], &args[2]) {
                (Value::Int(x), Value::Int(lo), Value::Int(hi)) => {
                    if lo > hi {
                        return Err(RuntimeError {
                            message: "std.math.clamp: min > max".into(),
                            span,
                        });
                    }
                    Ok(Value::Int((*x).clamp(*lo, *hi)))
                }
                _ => unreachable!(),
            },
            ("math", "pow") => match (&args[0], &args[1]) {
                (Value::Float(b), Value::Float(e)) => Ok(Value::Float(b.powf(*e))),
                _ => unreachable!(),
            },
            ("math", "sqrt") => match args[0] {
                Value::Float(x) => Ok(Value::Float(x.sqrt())),
                _ => unreachable!(),
            },
            ("math", "floor") => match args[0] {
                Value::Float(x) => Ok(Value::Float(x.floor())),
                _ => unreachable!(),
            },
            ("math", "ceil") => match args[0] {
                Value::Float(x) => Ok(Value::Float(x.ceil())),
                _ => unreachable!(),
            },
            ("math", "sin") => match args[0] {
                Value::Float(x) => Ok(Value::Float(x.sin())),
                _ => unreachable!(),
            },
            ("math", "cos") => match args[0] {
                Value::Float(x) => Ok(Value::Float(x.cos())),
                _ => unreachable!(),
            },
            ("math", "log") => match args[0] {
                Value::Float(x) => Ok(Value::Float(x.ln())),
                _ => unreachable!(),
            },
            ("math", "pi") => Ok(Value::Float(std::f64::consts::PI)),
            ("math", "e") => Ok(Value::Float(std::f64::consts::E)),
            ("math", "rand_int") => match (args[0].clone(), args[1].clone()) {
                (Value::Int(mut lo), Value::Int(mut hi)) => {
                    if hi < lo {
                        std::mem::swap(&mut lo, &mut hi);
                    }
                    let mut x = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos() as u64)
                        .unwrap_or(88172645463325252)
                        ^ (self.alloc_id() as u64).wrapping_mul(0x9e3779b97f4a7c15);
                    if x == 0 {
                        x = 88172645463325252;
                    }
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    let span_u = (hi.wrapping_sub(lo) as u64).saturating_add(1);
                    Ok(Value::Int(lo.wrapping_add((x % span_u) as i64)))
                }
                _ => unreachable!(),
            },
            ("strings", "trim") => match &args[0] {
                Value::String(s) => Ok(Value::String(s.trim().to_owned())),
                _ => unreachable!(),
            },
            ("strings", "to_upper") => match &args[0] {
                Value::String(s) => Ok(Value::String(s.to_uppercase())),
                _ => unreachable!(),
            },
            ("strings", "to_lower") => match &args[0] {
                Value::String(s) => Ok(Value::String(s.to_lowercase())),
                _ => unreachable!(),
            },
            ("strings", "contains") => match (&args[0], &args[1]) {
                (Value::String(s), Value::String(sub)) => Ok(Value::Bool(s.contains(sub.as_str()))),
                _ => unreachable!(),
            },
            ("strings", "starts_with") => match (&args[0], &args[1]) {
                (Value::String(s), Value::String(p)) => Ok(Value::Bool(s.starts_with(p.as_str()))),
                _ => unreachable!(),
            },
            ("strings", "ends_with") => match (&args[0], &args[1]) {
                (Value::String(s), Value::String(p)) => Ok(Value::Bool(s.ends_with(p.as_str()))),
                _ => unreachable!(),
            },
            ("strings", "replace") => match (&args[0], &args[1], &args[2]) {
                (Value::String(s), Value::String(from), Value::String(to)) => {
                    Ok(Value::String(s.replace(from.as_str(), to.as_str())))
                }
                _ => unreachable!(),
            },
            ("strings", "split") => match (&args[0], &args[1]) {
                (Value::String(s), Value::String(sep)) => Ok(Value::Array(
                    s.split(sep.as_str())
                        .map(|p| Value::String(p.to_owned()))
                        .collect(),
                )),
                _ => unreachable!(),
            },
            ("strings", "join") => match (&args[0], &args[1]) {
                (Value::Array(parts), Value::String(sep)) => {
                    let strs: Vec<&str> = parts
                        .iter()
                        .map(|v| match v {
                            Value::String(s) => s.as_str(),
                            _ => "",
                        })
                        .collect();
                    Ok(Value::String(strs.join(sep.as_str())))
                }
                _ => unreachable!(),
            },
            ("io", "read_line") => {
                let mut line = String::new();
                std::io::stdin()
                    .read_line(&mut line)
                    .map_err(|e| RuntimeError {
                        message: format!("I/O error in std.io.read_line: {}", e),
                        span,
                    })?;
                Ok(Value::String(
                    line.trim_end_matches(['\r', '\n']).to_owned(),
                ))
            }
            ("io", "read_int") => {
                let mut line = String::new();
                std::io::stdin()
                    .read_line(&mut line)
                    .map_err(|e| RuntimeError {
                        message: format!("I/O error in std.io.read_int: {}", e),
                        span,
                    })?;
                let opt_def = self.resolution.option_def.expect("Option");
                match line.trim().parse::<i64>() {
                    Ok(n) => Ok(Value::Enum {
                        def_id: opt_def,
                        variant: self.prelude_variant(opt_def, "Some"),
                        fields: vec![Value::Int(n)],
                    }),
                    Err(_) => Ok(Value::Enum {
                        def_id: opt_def,
                        variant: self.prelude_variant(opt_def, "None"),
                        fields: Vec::new(),
                    }),
                }
            }
            ("io", "read_float") => {
                let mut line = String::new();
                std::io::stdin()
                    .read_line(&mut line)
                    .map_err(|e| RuntimeError {
                        message: format!("I/O error in std.io.read_float: {}", e),
                        span,
                    })?;
                let opt_def = self.resolution.option_def.expect("Option");
                match line.trim().parse::<f64>() {
                    Ok(f) => Ok(Value::Enum {
                        def_id: opt_def,
                        variant: self.prelude_variant(opt_def, "Some"),
                        fields: vec![Value::Float(f)],
                    }),
                    Err(_) => Ok(Value::Enum {
                        def_id: opt_def,
                        variant: self.prelude_variant(opt_def, "None"),
                        fields: Vec::new(),
                    }),
                }
            }
            ("io", "input") => match &args[0] {
                Value::String(prompt) => {
                    write!(self.output, "{}", prompt).map_err(|e| RuntimeError {
                        message: format!("I/O error in std.io.input: {}", e),
                        span,
                    })?;
                    self.output.flush().map_err(|e| RuntimeError {
                        message: format!("I/O error in std.io.input: {}", e),
                        span,
                    })?;
                    let mut line = String::new();
                    std::io::stdin()
                        .read_line(&mut line)
                        .map_err(|e| RuntimeError {
                            message: format!("I/O error in std.io.input: {}", e),
                            span,
                        })?;
                    while line.ends_with('\n') || line.ends_with('\r') {
                        line.pop();
                    }
                    Ok(Value::String(line))
                }
                _ => unreachable!(),
            },
            ("io", "input_int") => match &args[0] {
                Value::String(prompt) => loop {
                    write!(self.output, "{}", prompt).map_err(|e| RuntimeError {
                        message: format!("I/O error in std.io.input_int: {}", e),
                        span,
                    })?;
                    self.output.flush().map_err(|e| RuntimeError {
                        message: format!("I/O error in std.io.input_int: {}", e),
                        span,
                    })?;
                    let mut line = String::new();
                    let nbytes =
                        std::io::stdin()
                            .read_line(&mut line)
                            .map_err(|e| RuntimeError {
                                message: format!("I/O error in std.io.input_int: {}", e),
                                span,
                            })?;
                    if nbytes == 0 {
                        return Ok(Value::Int(0));
                    }
                    if let Ok(n) = line.trim().parse::<i64>() {
                        return Ok(Value::Int(n));
                    }
                    let _ = writeln!(self.output, "Please enter a valid integer.");
                },
                _ => unreachable!(),
            },
            ("io", "input_float") => match &args[0] {
                Value::String(prompt) => loop {
                    write!(self.output, "{}", prompt).map_err(|e| RuntimeError {
                        message: format!("I/O error in std.io.input_float: {}", e),
                        span,
                    })?;
                    self.output.flush().map_err(|e| RuntimeError {
                        message: format!("I/O error in std.io.input_float: {}", e),
                        span,
                    })?;
                    let mut line = String::new();
                    let nbytes =
                        std::io::stdin()
                            .read_line(&mut line)
                            .map_err(|e| RuntimeError {
                                message: format!("I/O error in std.io.input_float: {}", e),
                                span,
                            })?;
                    if nbytes == 0 {
                        return Ok(Value::Float(0.0));
                    }
                    if let Ok(f) = line.trim().parse::<f64>() {
                        return Ok(Value::Float(f));
                    }
                    let _ = writeln!(self.output, "Please enter a valid number.");
                },
                _ => unreachable!(),
            },
            ("io", "eprint") => match &args[0] {
                Value::String(s) => {
                    eprintln!("{}", s);
                    Ok(Value::Unit)
                }
                _ => unreachable!(),
            },
            ("io", "write") => match &args[0] {
                Value::String(s) => {
                    write!(self.output, "{}", s).map_err(|e| RuntimeError {
                        message: format!("I/O error in std.io.write: {}", e),
                        span,
                    })?;
                    self.output.flush().map_err(|e| RuntimeError {
                        message: format!("I/O error in std.io.write: {}", e),
                        span,
                    })?;
                    Ok(Value::Unit)
                }
                _ => unreachable!(),
            },
            ("fs", "exists") => match &args[0] {
                Value::String(p) => Ok(Value::Bool(std::path::Path::new(p).exists())),
                _ => unreachable!(),
            },
            ("fs", "read_file") => match &args[0] {
                Value::String(p) => {
                    let res_def = self.resolution.result_def.expect("Result");
                    match std::fs::read_to_string(p) {
                        Ok(content) => Ok(Value::Enum {
                            def_id: res_def,
                            variant: self.prelude_variant(res_def, "Ok"),
                            fields: vec![Value::String(content)],
                        }),
                        Err(e) => Ok(Value::Enum {
                            def_id: res_def,
                            variant: self.prelude_variant(res_def, "Err"),
                            fields: vec![Value::String(e.to_string())],
                        }),
                    }
                }
                _ => unreachable!(),
            },
            ("fs", "write_file") => match (&args[0], &args[1]) {
                (Value::String(p), Value::String(content)) => {
                    let res_def = self.resolution.result_def.expect("Result");
                    match std::fs::write(p, content) {
                        Ok(()) => Ok(Value::Enum {
                            def_id: res_def,
                            variant: self.prelude_variant(res_def, "Ok"),
                            fields: vec![Value::Unit],
                        }),
                        Err(e) => Ok(Value::Enum {
                            def_id: res_def,
                            variant: self.prelude_variant(res_def, "Err"),
                            fields: vec![Value::String(e.to_string())],
                        }),
                    }
                }
                _ => unreachable!(),
            },
            ("env", "args") => Ok(Value::Array(std::env::args().map(Value::String).collect())),
            ("env", "var") => match &args[0] {
                Value::String(name) => {
                    let opt_def = self.resolution.option_def.expect("Option");
                    match std::env::var(name) {
                        Ok(val) => Ok(Value::Enum {
                            def_id: opt_def,
                            variant: self.prelude_variant(opt_def, "Some"),
                            fields: vec![Value::String(val)],
                        }),
                        Err(_) => Ok(Value::Enum {
                            def_id: opt_def,
                            variant: self.prelude_variant(opt_def, "None"),
                            fields: Vec::new(),
                        }),
                    }
                }
                _ => unreachable!(),
            },
            ("time", "now_ms") => {
                let ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                Ok(Value::Int(ms))
            }
            ("time", "sleep_ms") => match args[0] {
                Value::Int(ms) => {
                    if ms > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(ms as u64));
                    }
                    Ok(Value::Unit)
                }
                _ => unreachable!(),
            },
            ("sync", "spawn") => {
                let id = self.alloc_id();
                let task_fn = args.into_iter().next().unwrap();
                let functions = self.functions;
                let resolution = self.resolution;
                let interner = self.interner;
                let shared = Arc::clone(&self.shared);
                let scope = self.scope;
                let handle = self.scope.spawn(move || {
                    let out_buf = Arc::clone(&shared.child_output);
                    let mut child = Interpreter {
                        functions,
                        resolution,
                        interner,
                        frames: Vec::new(),
                        shared,
                        scope,
                        output: InterpOut::Buffered(out_buf),
                    };
                    child.invoke_value(task_fn, Vec::new(), span)
                });
                self.shared.tasks.lock().unwrap().insert(id, handle);
                Ok(Value::Int(id))
            }
            ("sync", "join") => match args[0] {
                Value::Int(id) => {
                    let handle = self.shared.tasks.lock().unwrap().remove(&id);
                    let Some(h) = handle else {
                        return Err(RuntimeError {
                            message: format!("invalid task handle `{}` in std.sync.join", id),
                            span,
                        });
                    };
                    let val = h.join().map_err(|_| RuntimeError {
                        message: "spawned thread panicked".into(),
                        span,
                    })??;
                    self.flush_child_output();
                    Ok(val)
                }
                _ => unreachable!(),
            },
            ("sync", "chan_new") => {
                let id = self.alloc_id();
                self.shared
                    .chans
                    .lock()
                    .unwrap()
                    .insert(id, Arc::new((Mutex::new(VecDeque::new()), Condvar::new())));
                Ok(Value::Int(id))
            }
            ("sync", "chan_send") => match (&args[0], &args[1]) {
                (Value::Int(id), Value::Int(val)) => {
                    let ch = self.shared.chans.lock().unwrap().get(id).cloned();
                    if let Some(pair) = ch {
                        let (lock, cv) = &*pair;
                        let mut q = lock.lock().unwrap();
                        q.push_back(*val);
                        cv.notify_one();
                    }
                    Ok(Value::Unit)
                }
                _ => unreachable!(),
            },
            ("sync", "chan_recv") => match args[0] {
                Value::Int(id) => {
                    let ch = self.shared.chans.lock().unwrap().get(&id).cloned();
                    let val = if let Some(pair) = ch {
                        let (lock, cv) = &*pair;
                        let mut q = lock.lock().unwrap();
                        while q.is_empty() {
                            q = cv.wait(q).unwrap();
                        }
                        q.pop_front().unwrap_or(0)
                    } else {
                        0
                    };
                    Ok(Value::Int(val))
                }
                _ => unreachable!(),
            },
            ("sync", "mutex_new") => match args[0] {
                Value::Int(val) => {
                    let id = self.alloc_id();
                    self.shared
                        .mutexes
                        .lock()
                        .unwrap()
                        .insert(id, Arc::new((Mutex::new((false, val)), Condvar::new())));
                    Ok(Value::Int(id))
                }
                _ => unreachable!(),
            },
            ("sync", "mutex_lock_get") => match args[0] {
                Value::Int(id) => {
                    let mu = self.shared.mutexes.lock().unwrap().get(&id).cloned();
                    let val = if let Some(pair) = mu {
                        let (lock, cv) = &*pair;
                        let mut st = lock.lock().unwrap();
                        while st.0 {
                            st = cv.wait(st).unwrap();
                        }
                        st.0 = true;
                        st.1
                    } else {
                        0
                    };
                    Ok(Value::Int(val))
                }
                _ => unreachable!(),
            },
            ("sync", "mutex_set_unlock") => match (&args[0], &args[1]) {
                (Value::Int(id), Value::Int(val)) => {
                    let mu = self.shared.mutexes.lock().unwrap().get(id).cloned();
                    if let Some(pair) = mu {
                        let (lock, cv) = &*pair;
                        let mut st = lock.lock().unwrap();
                        st.1 = *val;
                        st.0 = false;
                        cv.notify_one();
                    }
                    Ok(Value::Unit)
                }
                _ => unreachable!(),
            },
            ("mem", "box_new") => match args[0] {
                Value::Int(val) => {
                    let id = self.alloc_id();
                    self.shared.boxes.lock().unwrap().insert(id, val);
                    Ok(Value::Int(id))
                }
                _ => unreachable!(),
            },
            ("mem", "box_get") => match args[0] {
                Value::Int(id) => match self.shared.boxes.lock().unwrap().get(&id) {
                    Some(val) => Ok(Value::Int(*val)),
                    None => Err(RuntimeError {
                        message: format!(
                            "invalid box handle `{id}` (use-after-free, double-free, or never allocated)"
                        ),
                        span,
                    }),
                },
                _ => unreachable!(),
            },
            ("mem", "box_set") => match (&args[0], &args[1]) {
                (Value::Int(id), Value::Int(val)) => {
                    let mut boxes = self.shared.boxes.lock().unwrap();
                    if boxes.contains_key(id) {
                        boxes.insert(*id, *val);
                        Ok(Value::Unit)
                    } else {
                        Err(RuntimeError {
                            message: format!(
                                "invalid box handle `{id}` (use-after-free, double-free, or never allocated)"
                            ),
                            span,
                        })
                    }
                }
                _ => unreachable!(),
            },
            ("mem", "box_free") => match args[0] {
                Value::Int(id) => {
                    if self.shared.boxes.lock().unwrap().remove(&id).is_some() {
                        Ok(Value::Unit)
                    } else {
                        Err(RuntimeError {
                            message: format!(
                                "double-free of box handle `{id}` (already freed or never allocated)"
                            ),
                            span,
                        })
                    }
                }
                _ => unreachable!(),
            },
            ("mem", "rc_new") => match args[0] {
                Value::Int(val) => {
                    let id = self.alloc_id();
                    self.shared.rcs.lock().unwrap().insert(id, (1, val));
                    Ok(Value::Int(id))
                }
                _ => unreachable!(),
            },
            ("mem", "rc_clone") => match args[0] {
                Value::Int(id) => {
                    let mut rcs = self.shared.rcs.lock().unwrap();
                    if let Some((cnt, _)) = rcs.get_mut(&id) {
                        *cnt += 1;
                        Ok(Value::Int(id))
                    } else {
                        Err(RuntimeError {
                            message: format!(
                                "invalid rc handle `{id}` (use-after-drop, double-drop, or never allocated)"
                            ),
                            span,
                        })
                    }
                }
                _ => unreachable!(),
            },
            ("mem", "rc_get") => match args[0] {
                Value::Int(id) => match self.shared.rcs.lock().unwrap().get(&id) {
                    Some((_, v)) => Ok(Value::Int(*v)),
                    None => Err(RuntimeError {
                        message: format!(
                            "invalid rc handle `{id}` (use-after-drop, double-drop, or never allocated)"
                        ),
                        span,
                    }),
                },
                _ => unreachable!(),
            },
            ("mem", "rc_count") => match args[0] {
                Value::Int(id) => match self.shared.rcs.lock().unwrap().get(&id) {
                    Some((c, _)) => Ok(Value::Int(*c)),
                    None => Err(RuntimeError {
                        message: format!(
                            "invalid rc handle `{id}` (use-after-drop, double-drop, or never allocated)"
                        ),
                        span,
                    }),
                },
                _ => unreachable!(),
            },
            ("mem", "rc_drop") => match args[0] {
                Value::Int(id) => {
                    let mut rcs = self.shared.rcs.lock().unwrap();
                    match rcs.get_mut(&id) {
                        Some((cnt, _)) => {
                            *cnt -= 1;
                            if *cnt <= 0 {
                                rcs.remove(&id);
                            }
                            Ok(Value::Unit)
                        }
                        None => Err(RuntimeError {
                            message: format!(
                                "double-drop of rc handle `{id}` (already dropped or never allocated)"
                            ),
                            span,
                        }),
                    }
                }
                _ => unreachable!(),
            },
            ("collections", "map_new") => {
                let id = self.alloc_id();
                self.shared.maps.lock().unwrap().insert(id, HashMap::new());
                Ok(Value::Int(id))
            }
            ("collections", "map_set") => match (&args[0], &args[1], &args[2]) {
                (Value::Int(id), Value::String(k), Value::Int(v)) => {
                    if let Some(m) = self.shared.maps.lock().unwrap().get_mut(id) {
                        m.insert(k.clone(), *v);
                    }
                    Ok(Value::Unit)
                }
                _ => unreachable!(),
            },
            ("collections", "map_get") => match (&args[0], &args[1]) {
                (Value::Int(id), Value::String(k)) => {
                    let opt_def = self.resolution.option_def.expect("Option");
                    let val = self
                        .shared
                        .maps
                        .lock()
                        .unwrap()
                        .get(id)
                        .and_then(|m| m.get(k))
                        .copied();
                    match val {
                        Some(v) => Ok(Value::Enum {
                            def_id: opt_def,
                            variant: self.prelude_variant(opt_def, "Some"),
                            fields: vec![Value::Int(v)],
                        }),
                        None => Ok(Value::Enum {
                            def_id: opt_def,
                            variant: self.prelude_variant(opt_def, "None"),
                            fields: Vec::new(),
                        }),
                    }
                }
                _ => unreachable!(),
            },
            ("collections", "map_has") => match (&args[0], &args[1]) {
                (Value::Int(id), Value::String(k)) => Ok(Value::Bool(
                    self.shared
                        .maps
                        .lock()
                        .unwrap()
                        .get(id)
                        .is_some_and(|m| m.contains_key(k)),
                )),
                _ => unreachable!(),
            },
            ("collections", "map_remove") => match (&args[0], &args[1]) {
                (Value::Int(id), Value::String(k)) => Ok(Value::Bool(
                    self.shared
                        .maps
                        .lock()
                        .unwrap()
                        .get_mut(id)
                        .is_some_and(|m| m.remove(k).is_some()),
                )),
                _ => unreachable!(),
            },
            ("collections", "map_len") => match &args[0] {
                Value::Int(id) => Ok(Value::Int(
                    self.shared
                        .maps
                        .lock()
                        .unwrap()
                        .get(id)
                        .map(|m| m.len() as i64)
                        .unwrap_or(0),
                )),
                _ => unreachable!(),
            },
            ("collections", "map_keys") => match &args[0] {
                Value::Int(id) => {
                    let mut keys: Vec<String> = self
                        .shared
                        .maps
                        .lock()
                        .unwrap()
                        .get(id)
                        .map(|m| m.keys().cloned().collect())
                        .unwrap_or_default();
                    keys.sort();
                    Ok(Value::Array(keys.into_iter().map(Value::String).collect()))
                }
                _ => unreachable!(),
            },
            ("fs", "create_dir") => match &args[0] {
                Value::String(p) => {
                    let res_def = self.resolution.result_def.expect("Result");
                    match std::fs::create_dir_all(p) {
                        Ok(()) => Ok(Value::Enum {
                            def_id: res_def,
                            variant: self.prelude_variant(res_def, "Ok"),
                            fields: vec![Value::Unit],
                        }),
                        Err(e) => Ok(Value::Enum {
                            def_id: res_def,
                            variant: self.prelude_variant(res_def, "Err"),
                            fields: vec![Value::String(e.to_string())],
                        }),
                    }
                }
                _ => unreachable!(),
            },
            ("fs", "remove_file") => match &args[0] {
                Value::String(p) => {
                    let res_def = self.resolution.result_def.expect("Result");
                    match std::fs::remove_file(p) {
                        Ok(()) => Ok(Value::Enum {
                            def_id: res_def,
                            variant: self.prelude_variant(res_def, "Ok"),
                            fields: vec![Value::Unit],
                        }),
                        Err(e) => Ok(Value::Enum {
                            def_id: res_def,
                            variant: self.prelude_variant(res_def, "Err"),
                            fields: vec![Value::String(e.to_string())],
                        }),
                    }
                }
                _ => unreachable!(),
            },
            ("env", "current_dir") => {
                let res_def = self.resolution.result_def.expect("Result");
                match std::env::current_dir() {
                    Ok(p) => Ok(Value::Enum {
                        def_id: res_def,
                        variant: self.prelude_variant(res_def, "Ok"),
                        fields: vec![Value::String(p.to_string_lossy().into_owned())],
                    }),
                    Err(e) => Ok(Value::Enum {
                        def_id: res_def,
                        variant: self.prelude_variant(res_def, "Err"),
                        fields: vec![Value::String(e.to_string())],
                    }),
                }
            }
            ("process", "exec") => match &args[0] {
                Value::String(cmd_str) => {
                    let res_def = self.resolution.result_def.expect("Result");
                    let out = if cfg!(windows) {
                        std::process::Command::new("cmd")
                            .args(["/C", cmd_str])
                            .status()
                    } else {
                        std::process::Command::new("sh")
                            .args(["-c", cmd_str])
                            .status()
                    };
                    match out {
                        Ok(status) => Ok(Value::Enum {
                            def_id: res_def,
                            variant: self.prelude_variant(res_def, "Ok"),
                            fields: vec![Value::Int(status.code().unwrap_or(-1) as i64)],
                        }),
                        Err(e) => Ok(Value::Enum {
                            def_id: res_def,
                            variant: self.prelude_variant(res_def, "Err"),
                            fields: vec![Value::String(e.to_string())],
                        }),
                    }
                }
                _ => unreachable!(),
            },
            ("net", "tcp_listen") => match (&args[0], &args[1]) {
                (Value::String(host), Value::Int(port)) => {
                    let res_def = self.resolution.result_def.expect("Result");
                    match std::net::TcpListener::bind((host.as_str(), *port as u16)) {
                        Ok(listener) => {
                            let id = self.alloc_id();
                            self.shared.listeners.lock().unwrap().insert(id, listener);
                            Ok(Value::Enum {
                                def_id: res_def,
                                variant: self.prelude_variant(res_def, "Ok"),
                                fields: vec![Value::Int(id)],
                            })
                        }
                        Err(e) => Ok(Value::Enum {
                            def_id: res_def,
                            variant: self.prelude_variant(res_def, "Err"),
                            fields: vec![Value::String(e.to_string())],
                        }),
                    }
                }
                _ => unreachable!(),
            },
            ("net", "tcp_accept") => match args[0] {
                Value::Int(id) => {
                    let res_def = self.resolution.result_def.expect("Result");
                    let listener_res = {
                        let listeners = self.shared.listeners.lock().unwrap();
                        listeners.get(&id).map(|l| l.try_clone())
                    };
                    if let Some(Ok(listener)) = listener_res {
                        match listener.accept() {
                            Ok((stream, _)) => {
                                let sid = self.alloc_id();
                                self.shared.sockets.lock().unwrap().insert(sid, stream);
                                Ok(Value::Enum {
                                    def_id: res_def,
                                    variant: self.prelude_variant(res_def, "Ok"),
                                    fields: vec![Value::Int(sid)],
                                })
                            }
                            Err(e) => Ok(Value::Enum {
                                def_id: res_def,
                                variant: self.prelude_variant(res_def, "Err"),
                                fields: vec![Value::String(e.to_string())],
                            }),
                        }
                    } else {
                        Ok(Value::Enum {
                            def_id: res_def,
                            variant: self.prelude_variant(res_def, "Err"),
                            fields: vec![Value::String("invalid listener handle".into())],
                        })
                    }
                }
                _ => unreachable!(),
            },
            ("net", "tcp_connect") => match (&args[0], &args[1]) {
                (Value::String(host), Value::Int(port)) => {
                    let res_def = self.resolution.result_def.expect("Result");
                    match std::net::TcpStream::connect((host.as_str(), *port as u16)) {
                        Ok(stream) => {
                            let id = self.alloc_id();
                            self.shared.sockets.lock().unwrap().insert(id, stream);
                            Ok(Value::Enum {
                                def_id: res_def,
                                variant: self.prelude_variant(res_def, "Ok"),
                                fields: vec![Value::Int(id)],
                            })
                        }
                        Err(e) => Ok(Value::Enum {
                            def_id: res_def,
                            variant: self.prelude_variant(res_def, "Err"),
                            fields: vec![Value::String(e.to_string())],
                        }),
                    }
                }
                _ => unreachable!(),
            },
            ("net", "tcp_write") => match (&args[0], &args[1]) {
                (Value::Int(id), Value::String(data)) => {
                    use std::io::Write as _;
                    let res_def = self.resolution.result_def.expect("Result");
                    if let Some(stream) = self.shared.sockets.lock().unwrap().get_mut(id) {
                        match stream.write(data.as_bytes()) {
                            Ok(n) => Ok(Value::Enum {
                                def_id: res_def,
                                variant: self.prelude_variant(res_def, "Ok"),
                                fields: vec![Value::Int(n as i64)],
                            }),
                            Err(e) => Ok(Value::Enum {
                                def_id: res_def,
                                variant: self.prelude_variant(res_def, "Err"),
                                fields: vec![Value::String(e.to_string())],
                            }),
                        }
                    } else {
                        Ok(Value::Enum {
                            def_id: res_def,
                            variant: self.prelude_variant(res_def, "Err"),
                            fields: vec![Value::String("invalid socket handle".into())],
                        })
                    }
                }
                _ => unreachable!(),
            },
            ("net", "tcp_read") => match (&args[0], &args[1]) {
                (Value::Int(id), Value::Int(max_bytes)) => {
                    use std::io::Read as _;
                    let res_def = self.resolution.result_def.expect("Result");
                    if let Some(stream) = self.shared.sockets.lock().unwrap().get_mut(id) {
                        let mut buf = vec![0u8; (*max_bytes).max(0) as usize];
                        match stream.read(&mut buf) {
                            Ok(n) => Ok(Value::Enum {
                                def_id: res_def,
                                variant: self.prelude_variant(res_def, "Ok"),
                                fields: vec![Value::String(
                                    String::from_utf8_lossy(&buf[..n]).into_owned(),
                                )],
                            }),
                            Err(e) => Ok(Value::Enum {
                                def_id: res_def,
                                variant: self.prelude_variant(res_def, "Err"),
                                fields: vec![Value::String(e.to_string())],
                            }),
                        }
                    } else {
                        Ok(Value::Enum {
                            def_id: res_def,
                            variant: self.prelude_variant(res_def, "Err"),
                            fields: vec![Value::String("invalid socket handle".into())],
                        })
                    }
                }
                _ => unreachable!(),
            },
            ("net", "tcp_close") => match &args[0] {
                Value::Int(id) => {
                    self.shared.sockets.lock().unwrap().remove(id);
                    self.shared.listeners.lock().unwrap().remove(id);
                    Ok(Value::Unit)
                }
                _ => unreachable!(),
            },
            _ => Err(RuntimeError {
                message: format!("unknown std builtin `{}.{}`", sig.module, sig.name),
                span,
            }),
        }
    }

    fn invoke_value(
        &mut self,
        callee: Value,
        args: Vec<Value>,
        call_span: Span,
    ) -> Result<Value, RuntimeError> {
        match callee {
            Value::Function(def_id) => {
                let func = self.functions[&def_id];
                self.call_function(func, args, call_span)
            }
            Value::Closure {
                params,
                body,
                mut env,
            } => {
                if self.frames.len() >= MAX_CALL_DEPTH {
                    return Err(RuntimeError {
                        message: format!("maximum recursion depth ({}) exceeded", MAX_CALL_DEPTH),
                        span: call_span,
                    });
                }
                for (pdef, val) in params.into_iter().zip(args) {
                    env.insert(pdef, val);
                }
                self.frames.push(env);
                let res = self.eval_expr(&body);
                self.frames.pop();
                match res? {
                    Flow::Value(v) | Flow::Return(v) => Ok(v),
                    Flow::Break | Flow::Continue => Ok(Value::Unit),
                }
            }
            _ => unreachable!("typechecked callable"),
        }
    }

    fn assign_place(
        &mut self,
        target: &Expr,
        op: AssignOp,
        rhs_val: Value,
        span: Span,
    ) -> Result<Flow, RuntimeError> {
        if let ExprKind::Unary {
            op: UnaryOp::Deref,
            expr: ptr_expr,
        } = &target.kind
        {
            let ptr_val = match self.eval_expr(ptr_expr)? {
                Flow::Value(v) => v,
                other => return Ok(other),
            };
            let Value::Ref { frame_idx, def_id } = ptr_val else {
                unreachable!("typechecked deref assign");
            };
            let new_val = if op == AssignOp::Assign {
                rhs_val
            } else {
                let cur_val = self.deref_frame(frame_idx, def_id, span)?;
                let bin_op = assign_to_binary(op);
                self.apply_binary(bin_op, cur_val, rhs_val, span)?
            };
            match self.frames.get_mut(frame_idx) {
                Some(frame) => {
                    frame.insert(def_id, new_val);
                }
                None => {
                    return Err(RuntimeError {
                        message: "use of dangling reference (target frame already returned)".into(),
                        span,
                    });
                }
            }
            return Ok(Flow::Value(Value::Unit));
        }
        if let ExprKind::Index {
            target: arr_expr,
            index,
        } = target.kind.clone()
        {
            let idx = match self.eval_expr(&index)? {
                Flow::Value(Value::Int(i)) => i,
                Flow::Value(_) => unreachable!("typechecked Int"),
                other => return Ok(other),
            };
            let _ = idx;
            // Handle simple `arr[i] = val`
            let ExprKind::Var(_) = arr_expr.kind else {
                return Err(RuntimeError {
                    message: "complex nested index assignment not supported".into(),
                    span,
                });
            };
            let arr_def = self.resolution.node_to_def[&arr_expr.id];
            let mut arr_val = self.current_frame_mut()[&arr_def].clone();
            if let Value::Array(ref mut items) = arr_val {
                if idx < 0 || (idx as usize) >= items.len() {
                    return Err(RuntimeError {
                        message: format!(
                            "index out of bounds: index is {} but length is {}",
                            idx,
                            items.len()
                        ),
                        span,
                    });
                }
                let new_val = if op == AssignOp::Assign {
                    rhs_val
                } else {
                    let cur = items[idx as usize].clone();
                    self.apply_binary(assign_to_binary(op), cur, rhs_val, span)?
                };
                items[idx as usize] = new_val;
            }
            self.current_frame_mut().insert(arr_def, arr_val);
            return Ok(Flow::Value(Value::Unit));
        }
        let mut path = Vec::new();
        let mut cur = target;
        while let ExprKind::FieldAccess { object, field, .. } = &cur.kind {
            path.push(*field);
            cur = object;
        }
        path.reverse();
        let root_def = self.resolution.node_to_def[&cur.id];

        if path.is_empty() {
            let new_val = if op == AssignOp::Assign {
                rhs_val
            } else {
                let cur_val = self.current_frame_mut()[&root_def].clone();
                let bin_op = assign_to_binary(op);
                self.apply_binary(bin_op, cur_val, rhs_val, span)?
            };
            self.current_frame_mut().insert(root_def, new_val);
            return Ok(Flow::Value(Value::Unit));
        }

        let mut root_val = self.current_frame_mut()[&root_def].clone();
        self.mutate_field_path(&mut root_val, &path, op, rhs_val, span)?;
        self.current_frame_mut().insert(root_def, root_val);
        Ok(Flow::Value(Value::Unit))
    }

    fn mutate_field_path(
        &self,
        val: &mut Value,
        path: &[Symbol],
        op: AssignOp,
        rhs_val: Value,
        span: Span,
    ) -> Result<(), RuntimeError> {
        let Value::Struct { fields, .. } = val else {
            unreachable!("typechecked struct field mutation");
        };
        if path.len() == 1 {
            let field = path[0];
            let new_val = if op == AssignOp::Assign {
                rhs_val
            } else {
                let cur = fields[&field].clone();
                self.apply_binary(assign_to_binary(op), cur, rhs_val, span)?
            };
            fields.insert(field, new_val);
            Ok(())
        } else {
            let next = fields.get_mut(&path[0]).expect("field exists");
            self.mutate_field_path(next, &path[1..], op, rhs_val, span)
        }
    }

    fn match_pattern(
        &self,
        pattern: &Pattern,
        val: &Value,
        bindings: &mut Vec<(DefId, Value)>,
    ) -> bool {
        match pattern {
            Pattern::Wildcard(_) => true,
            Pattern::Literal(lit, _) => &literal_to_value(lit) == val,
            Pattern::Binding { id, name, .. } => {
                if let Some(&def_id) = self.resolution.node_to_def.get(id) {
                    if self.resolution.def(def_id).kind == DefKind::EnumVariant {
                        return matches!(val, Value::Enum { variant, .. } if variant == name);
                    }
                    bindings.push((def_id, val.clone()));
                }
                true
            }
            Pattern::Constructor {
                name,
                bindings: sub_pats,
                ..
            }
            | Pattern::EnumVariant {
                variant: name,
                bindings: sub_pats,
                ..
            } => {
                if let Value::Enum {
                    variant: val_var,
                    fields,
                    ..
                } = val
                {
                    if val_var != name || fields.len() != sub_pats.len() {
                        return false;
                    }
                    for (sp, fv) in sub_pats.iter().zip(fields.iter()) {
                        if !self.match_pattern(sp, fv, bindings) {
                            return false;
                        }
                    }
                    true
                } else {
                    false
                }
            }
        }
    }

    fn eval_binary(
        &mut self,
        op: BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
        span: Span,
    ) -> Result<Flow, RuntimeError> {
        let lval = match self.eval_expr(lhs)? {
            Flow::Value(v) => v,
            other => return Ok(other),
        };
        if op == BinaryOp::And {
            if let Value::Bool(false) = lval {
                return Ok(Flow::Value(Value::Bool(false)));
            }
            return self.eval_expr(rhs);
        }
        if op == BinaryOp::Or {
            if let Value::Bool(true) = lval {
                return Ok(Flow::Value(Value::Bool(true)));
            }
            return self.eval_expr(rhs);
        }
        let rval = match self.eval_expr(rhs)? {
            Flow::Value(v) => v,
            other => return Ok(other),
        };
        let res = self.apply_binary(op, lval, rval, span)?;
        Ok(Flow::Value(res))
    }

    fn apply_binary(
        &self,
        op: BinaryOp,
        lhs: Value,
        rhs: Value,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        match (lhs, rhs) {
            (Value::Int(a), Value::Int(b)) => match op {
                BinaryOp::Add => a
                    .checked_add(b)
                    .map(Value::Int)
                    .ok_or_else(|| RuntimeError {
                        message: "integer overflow in addition".into(),
                        span,
                    }),
                BinaryOp::Sub => a
                    .checked_sub(b)
                    .map(Value::Int)
                    .ok_or_else(|| RuntimeError {
                        message: "integer overflow in subtraction".into(),
                        span,
                    }),
                BinaryOp::Mul => a
                    .checked_mul(b)
                    .map(Value::Int)
                    .ok_or_else(|| RuntimeError {
                        message: "integer overflow in multiplication".into(),
                        span,
                    }),
                BinaryOp::Div => {
                    if b == 0 {
                        return Err(RuntimeError {
                            message: "division by zero".into(),
                            span,
                        });
                    }
                    a.checked_div(b)
                        .map(Value::Int)
                        .ok_or_else(|| RuntimeError {
                            message: "integer overflow in division".into(),
                            span,
                        })
                }
                BinaryOp::Rem => {
                    if b == 0 {
                        return Err(RuntimeError {
                            message: "remainder by zero".into(),
                            span,
                        });
                    }
                    a.checked_rem(b)
                        .map(Value::Int)
                        .ok_or_else(|| RuntimeError {
                            message: "integer overflow in remainder".into(),
                            span,
                        })
                }
                BinaryOp::Eq => Ok(Value::Bool(a == b)),
                BinaryOp::Ne => Ok(Value::Bool(a != b)),
                BinaryOp::Lt => Ok(Value::Bool(a < b)),
                BinaryOp::Le => Ok(Value::Bool(a <= b)),
                BinaryOp::Gt => Ok(Value::Bool(a > b)),
                BinaryOp::Ge => Ok(Value::Bool(a >= b)),
                BinaryOp::Range => Ok(Value::Range {
                    start: a,
                    end: b,
                    inclusive: false,
                }),
                BinaryOp::RangeInclusive => Ok(Value::Range {
                    start: a,
                    end: b,
                    inclusive: true,
                }),
                BinaryOp::And | BinaryOp::Or => unreachable!(),
            },
            (Value::Float(a), Value::Float(b)) => match op {
                BinaryOp::Add => Ok(Value::Float(a + b)),
                BinaryOp::Sub => Ok(Value::Float(a - b)),
                BinaryOp::Mul => Ok(Value::Float(a * b)),
                BinaryOp::Div => Ok(Value::Float(a / b)),
                BinaryOp::Eq => Ok(Value::Bool(a == b)),
                BinaryOp::Ne => Ok(Value::Bool(a != b)),
                BinaryOp::Lt => Ok(Value::Bool(a < b)),
                BinaryOp::Le => Ok(Value::Bool(a <= b)),
                BinaryOp::Gt => Ok(Value::Bool(a > b)),
                BinaryOp::Ge => Ok(Value::Bool(a >= b)),
                _ => unreachable!(),
            },
            (Value::Bool(a), Value::Bool(b)) => match op {
                BinaryOp::Eq => Ok(Value::Bool(a == b)),
                BinaryOp::Ne => Ok(Value::Bool(a != b)),
                _ => unreachable!(),
            },
            (Value::Char(a), Value::Char(b)) => match op {
                BinaryOp::Eq => Ok(Value::Bool(a == b)),
                BinaryOp::Ne => Ok(Value::Bool(a != b)),
                _ => unreachable!(),
            },
            (Value::String(a), Value::String(b)) => match op {
                BinaryOp::Add => Ok(Value::String(format!("{}{}", a, b))),
                BinaryOp::Eq => Ok(Value::Bool(a == b)),
                BinaryOp::Ne => Ok(Value::Bool(a != b)),
                _ => unreachable!(),
            },
            (Value::Unit, Value::Unit) => match op {
                BinaryOp::Eq => Ok(Value::Bool(true)),
                BinaryOp::Ne => Ok(Value::Bool(false)),
                _ => unreachable!(),
            },
            (a, b) => match op {
                BinaryOp::Eq => Ok(Value::Bool(a == b)),
                BinaryOp::Ne => Ok(Value::Bool(a != b)),
                _ => unreachable!("typechecked binary op"),
            },
        }
    }
}

fn assign_to_binary(op: AssignOp) -> BinaryOp {
    match op {
        AssignOp::AddAssign => BinaryOp::Add,
        AssignOp::SubAssign => BinaryOp::Sub,
        AssignOp::MulAssign => BinaryOp::Mul,
        AssignOp::DivAssign => BinaryOp::Div,
        AssignOp::RemAssign => BinaryOp::Rem,
        AssignOp::Assign => unreachable!(),
    }
}

fn literal_to_value(lit: &Literal) -> Value {
    match lit {
        Literal::Int(v) => Value::Int(*v),
        Literal::Float(v) => Value::Float(*v),
        Literal::Bool(v) => Value::Bool(*v),
        Literal::Char(c) => Value::Char(*c),
        Literal::String(s) => Value::String(s.clone()),
        Literal::Unit => Value::Unit,
    }
}
