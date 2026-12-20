use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::fs;
use std::path::Path;

use crate::ast::{
    BinaryOp, Block, ElseBranch, Expr, ExprKind, FnDecl, Item, Literal, Program, Stmt, UnaryOp,
};
use crate::diagnostics::DiagnosticBag;
use crate::driver::load_imports;
use crate::lexer::lex;
use crate::mir::lower_program;
use crate::ownership::check_ownership;
use crate::parser::parse_with_id_start;
use crate::resolve::{DefId, DefKind, ResolutionMap, resolve_program};
use crate::source::{SourceMap, StringInterner};
use crate::typecheck::{Type, TypeCheckResult, TypeId, typecheck_program};

pub fn compile_file_to_llvm_ir(entry_path: &Path) -> Result<String, String> {
    let source = fs::read_to_string(entry_path)
        .map_err(|e| format!("error: failed to read `{}`: {}\n", entry_path.display(), e))?;
    let file_name = entry_path.display().to_string();
    let base_dir = entry_path.parent();

    let mut sources = SourceMap::new();
    let fid = sources.add_file(&file_name, &source);
    let mut interner = StringInterner::new();
    let mut diags = DiagnosticBag::new();

    let tokens = lex(fid, &source, &mut interner, &mut diags);
    let (mut program, mut next_id) = parse_with_id_start(&tokens, &mut interner, &mut diags, 0);
    if let Some(dir) = base_dir {
        let mut visiting = HashSet::new();
        if let Ok(canon) = entry_path.canonicalize() {
            visiting.insert(canon);
        }
        load_imports(
            &mut program,
            dir,
            &mut sources,
            &mut interner,
            &mut diags,
            &mut visiting,
            &mut next_id,
        );
    }

    let resolution = resolve_program(&program, &mut interner, &mut diags);
    let tc = typecheck_program(&program, &resolution, &interner, &mut diags);
    let mir_bodies = lower_program(&program, &resolution);
    check_ownership(&mir_bodies, &resolution, &tc, &interner, &mut diags);

    if diags.has_errors() {
        return Err(diags.render_all(&sources));
    }

    // The LLVM emitter deliberately implements only a subset of the
    // language. Reject anything outside that subset with a clear error
    // instead of silently emitting wrong IR (missing calls became `0`).
    if let Some(construct) = find_unsupported_construct(&program) {
        return Err(format!(
            "error: LLVM IR emission is currently limited to simple programs \
             (plain functions, scalar literals/arithmetic, if/while/loop, assignments, \
             print of scalar/String/Unit values, and calls to user functions); \
             unsupported construct: {construct}"
        ));
    }

    Ok(emit_llvm_ir(&program, &resolution, &tc, &interner))
}

fn find_unsupported_construct(program: &Program) -> Option<&'static str> {
    for item in &program.items {
        match item {
            Item::Function(f) => {
                if !f.generic_params.is_empty() {
                    return Some("generic functions");
                }
                if let Some(what) = find_unsupported_block(&f.body) {
                    return Some(what);
                }
            }
            Item::Struct(_) => return Some("structs"),
            Item::Enum(_) => return Some("enums"),
            Item::Trait(_) => return Some("traits"),
            Item::Impl(_) => return Some("methods (impl blocks)"),
            Item::Import(_) => return Some("imports"),
        }
    }
    None
}

fn find_unsupported_block(block: &Block) -> Option<&'static str> {
    for stmt in &block.stmts {
        if let Some(what) = find_unsupported_stmt(stmt) {
            return Some(what);
        }
    }
    match &block.tail {
        Some(tail) => find_unsupported_expr(tail),
        None => None,
    }
}

fn find_unsupported_stmt(stmt: &Stmt) -> Option<&'static str> {
    match stmt {
        Stmt::VarDecl { init, .. } | Stmt::TupleDecl { init, .. } => find_unsupported_expr(init),
        Stmt::Return { value, .. } => match value {
            Some(e) => find_unsupported_expr(e),
            None => None,
        },
        Stmt::While { cond, body, .. } => {
            find_unsupported_expr(cond).or_else(|| find_unsupported_block(body))
        }
        Stmt::Loop { body, .. } => find_unsupported_block(body),
        Stmt::For { .. } => Some("for loops"),
        Stmt::Expr { expr, .. } => find_unsupported_expr(expr),
        Stmt::Break { .. } | Stmt::Continue { .. } => None,
        Stmt::FnDecl { .. } => Some("nested functions"),
    }
}

fn find_unsupported_expr(expr: &Expr) -> Option<&'static str> {
    match &expr.kind {
        ExprKind::Literal(_) | ExprKind::Var(_) => None,
        ExprKind::StringInterp(_) => Some("string interpolation"),
        ExprKind::Unary { op, expr: inner } => match op {
            UnaryOp::Neg | UnaryOp::Not => find_unsupported_expr(inner),
            UnaryOp::Ref | UnaryOp::RefMut | UnaryOp::Deref => Some("references and dereference"),
        },
        ExprKind::Cast { .. } => Some("casts"),
        ExprKind::Try(_) => Some("the `?` operator"),
        ExprKind::Binary { op, lhs, rhs } => match op {
            BinaryOp::Range | BinaryOp::RangeInclusive => Some("ranges"),
            _ => find_unsupported_expr(lhs).or_else(|| find_unsupported_expr(rhs)),
        },
        ExprKind::Assign { target, value, .. } => {
            find_unsupported_expr(target).or_else(|| find_unsupported_expr(value))
        }
        ExprKind::Call { callee, args } => {
            find_unsupported_expr(callee).or_else(|| args.iter().find_map(find_unsupported_expr))
        }
        ExprKind::Pipe { .. } => Some("pipelines"),
        ExprKind::Closure { .. } => Some("closures"),
        ExprKind::FieldAccess { .. } => Some("field and method access"),
        ExprKind::Index { .. } => Some("indexing"),
        ExprKind::TupleIndex { .. } => Some("tuple indexing"),
        ExprKind::ArrayLit(_) => Some("array literals"),
        ExprKind::TupleLit(_) => Some("tuple literals"),
        ExprKind::MapLit(_) => Some("map literals"),
        ExprKind::SetLit(_) => Some("set literals"),
        ExprKind::StructLit { .. } => Some("struct literals"),
        ExprKind::Match { .. } => Some("match expressions"),
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => find_unsupported_expr(cond)
            .or_else(|| find_unsupported_block(then_block))
            .or_else(|| match else_branch {
                Some(ElseBranch::Block(b)) => find_unsupported_block(b),
                Some(ElseBranch::If(e)) => find_unsupported_expr(e),
                None => None,
            }),
        ExprKind::IfLet { .. } => Some("if let"),
        ExprKind::Block(_) | ExprKind::Unsafe(_) => Some("nested blocks"),
        ExprKind::Async(_) => Some("async blocks"),
        ExprKind::Await(_) => Some("await"),
    }
}

pub fn emit_llvm_ir(
    program: &Program,
    resolution: &ResolutionMap,
    tc: &TypeCheckResult,
    interner: &StringInterner,
) -> String {
    let mut ll = LlvmEmitter {
        globals: String::new(),
        fns: String::new(),
        resolution,
        tc,
        interner,
        reg_counter: 0,
        lbl_counter: 0,
        str_counter: 0,
        str_map: HashMap::new(),
        var_ptrs: HashMap::new(),
        loop_stack: Vec::new(),
    };
    ll.emit_program(program);
    let mut out = String::from(
        "; Swan LLVM IR (target-independent)\n\
         declare i32 @printf(ptr, ...)\n\
         declare i32 @strcmp(ptr, ptr)\n\
         @.fmt_int = private unnamed_addr constant [5 x i8] c\"%lld\\0A\\00\"\n\
         @.fmt_flt = private unnamed_addr constant [4 x i8] c\"%g\\0A\\00\"\n\
         @.fmt_str = private unnamed_addr constant [4 x i8] c\"%s\\0A\\00\"\n\
         @.fmt_char = private unnamed_addr constant [4 x i8] c\"%c\\0A\\00\"\n\
         @.str_true = private unnamed_addr constant [5 x i8] c\"true\\00\"\n\
         @.str_false = private unnamed_addr constant [6 x i8] c\"false\\00\"\n\
         @.str_unit = private unnamed_addr constant [3 x i8] c\"()\\00\"\n",
    );
    out.push_str(&ll.globals);
    out.push('\n');
    out.push_str(&ll.fns);
    out
}

struct LlvmEmitter<'a> {
    globals: String,
    fns: String,
    resolution: &'a ResolutionMap,
    tc: &'a TypeCheckResult,
    interner: &'a StringInterner,
    reg_counter: usize,
    lbl_counter: usize,
    str_counter: usize,
    str_map: HashMap<String, (String, usize)>,
    var_ptrs: HashMap<DefId, String>,
    loop_stack: Vec<(String, String)>,
}

impl<'a> LlvmEmitter<'a> {
    fn next_reg(&mut self) -> String {
        let id = self.reg_counter;
        self.reg_counter += 1;
        format!("%r{}", id)
    }

    fn next_lbl(&mut self, prefix: &str) -> String {
        let id = self.lbl_counter;
        self.lbl_counter += 1;
        format!("{}_{}", prefix, id)
    }

    fn llvm_ty(&self, ty: TypeId) -> &'static str {
        match self.tc.types.get(ty) {
            Type::Int | Type::Char => "i64",
            Type::Float => "double",
            Type::Bool => "i1",
            Type::String => "ptr",
            Type::Unit | Type::Never | Type::Error => "void",
            _ => "i64",
        }
    }

    /// Emit `and`/`or` with short-circuit control flow instead of evaluating
    /// both operands unconditionally.
    fn emit_logical(&mut self, op: BinaryOp, lhs: &Expr, rhs: &Expr) -> (Option<String>, bool) {
        let (lv, lterm) = self.emit_expr(lhs);
        if lterm {
            return (None, true);
        }
        let l = lv.unwrap_or_else(|| "0".to_owned());
        let slot = self.next_reg();
        let _ = writeln!(self.fns, "  {} = alloca i1", slot);
        let rhs_lbl = self.next_lbl("sc_rhs");
        let false_lbl = self.next_lbl("sc_false");
        let true_lbl = self.next_lbl("sc_true");
        let merge = self.next_lbl("sc_merge");
        match op {
            BinaryOp::And => {
                let _ = writeln!(
                    self.fns,
                    "  br i1 {}, label %{}, label %{}",
                    l, rhs_lbl, false_lbl
                );
            }
            BinaryOp::Or => {
                let _ = writeln!(
                    self.fns,
                    "  br i1 {}, label %{}, label %{}",
                    l, true_lbl, rhs_lbl
                );
            }
            _ => unreachable!(),
        }
        let _ = writeln!(self.fns, "{}:", rhs_lbl);
        let (rv, rterm) = self.emit_expr(rhs);
        if !rterm {
            let r = rv.unwrap_or_else(|| "0".to_owned());
            let _ = writeln!(
                self.fns,
                "  br i1 {}, label %{}, label %{}",
                r, true_lbl, false_lbl
            );
        }
        let _ = writeln!(self.fns, "{}:", true_lbl);
        let _ = writeln!(self.fns, "  store i1 true, ptr {}", slot);
        let _ = writeln!(self.fns, "  br label %{}", merge);
        let _ = writeln!(self.fns, "{}:", false_lbl);
        let _ = writeln!(self.fns, "  store i1 false, ptr {}", slot);
        let _ = writeln!(self.fns, "  br label %{}", merge);
        let _ = writeln!(self.fns, "{}:", merge);
        let r = self.next_reg();
        let _ = writeln!(self.fns, "  {} = load i1, ptr {}", r, slot);
        (Some(r), false)
    }

    fn intern_str(&mut self, s: &str) -> (String, usize) {
        if let Some(existing) = self.str_map.get(s) {
            return existing.clone();
        }
        let id = self.str_counter;
        self.str_counter += 1;
        let gname = format!("@.str.{}", id);
        let mut esc = String::new();
        let mut byte_len = 1usize;
        for b in s.bytes() {
            byte_len += 1;
            match b {
                b'"' => esc.push_str("\\22"),
                b'\\' => esc.push_str("\\5C"),
                b'\n' => esc.push_str("\\0A"),
                b'\r' => esc.push_str("\\0D"),
                b'\t' => esc.push_str("\\09"),
                0x20..=0x7e => esc.push(b as char),
                other => {
                    let _ = write!(esc, "\\{:02X}", other);
                }
            }
        }
        let _ = writeln!(
            self.globals,
            "{} = private unnamed_addr constant [{} x i8] c\"{}\\00\"",
            gname, byte_len, esc
        );
        self.str_map.insert(s.to_owned(), (gname.clone(), byte_len));
        (gname, byte_len)
    }

    fn emit_program(&mut self, program: &Program) {
        for item in &program.items {
            if let Item::Function(f) = item
                && f.generic_params.is_empty()
            {
                self.emit_fn(f);
            }
        }
    }

    fn emit_fn(&mut self, f: &FnDecl) {
        self.reg_counter = 0;
        self.var_ptrs.clear();
        let fn_def = self.resolution.node_to_def[&f.id];
        let fn_ty = self.tc.def_types[&fn_def];
        let Type::Function { params: ptys, ret } = self.tc.types.get(fn_ty).clone() else {
            return;
        };
        let fname = self.interner.resolve(f.name);
        let llvm_name = if fname == "main" {
            "main".to_owned()
        } else {
            format!("swan_fn_{}", fn_def.0)
        };
        let ret_ty = if fname == "main" {
            "i32"
        } else {
            self.llvm_ty(ret)
        };

        let mut sig_params = Vec::new();
        for (i, (_p, pty)) in f.params.iter().zip(ptys.iter()).enumerate() {
            sig_params.push(format!("{} %arg{}", self.llvm_ty(*pty), i));
        }

        let _ = writeln!(
            self.fns,
            "define {} @{}({}) {{",
            ret_ty,
            llvm_name,
            sig_params.join(", ")
        );
        let _ = writeln!(self.fns, "entry:");

        for (i, (p, pty)) in f.params.iter().zip(ptys.iter()).enumerate() {
            let pdef = self.resolution.node_to_def[&p.id];
            let p_ll = self.llvm_ty(*pty);
            if p_ll != "void" {
                let ptr = self.next_reg();
                let _ = writeln!(self.fns, "  {} = alloca {}", ptr, p_ll);
                let _ = writeln!(self.fns, "  store {} %arg{}, ptr {}", p_ll, i, ptr);
                self.var_ptrs.insert(pdef, ptr);
            }
        }

        let (tail_val, terminated) = self.emit_block(&f.body);
        if !terminated {
            if fname == "main" {
                let _ = writeln!(self.fns, "  ret i32 0");
            } else if ret_ty == "void" {
                let _ = writeln!(self.fns, "  ret void");
            } else if let Some(v) = tail_val {
                let _ = writeln!(self.fns, "  ret {} {}", ret_ty, v);
            } else {
                let _ = writeln!(self.fns, "  ret {} 0", ret_ty);
            }
        }
        let _ = writeln!(self.fns, "}}\n");
    }

    fn emit_block(&mut self, block: &Block) -> (Option<String>, bool) {
        let mut terminated = false;
        for stmt in &block.stmts {
            if terminated {
                break;
            }
            terminated = self.emit_stmt(stmt);
        }
        if terminated {
            return (None, true);
        }
        if let Some(tail) = &block.tail {
            let (v, term) = self.emit_expr(tail);
            (v, term)
        } else {
            (None, false)
        }
    }

    fn emit_stmt(&mut self, stmt: &Stmt) -> bool {
        match stmt {
            Stmt::VarDecl { id, init, .. } => {
                let def_id = self.resolution.node_to_def[id];
                let ty = self.tc.def_types[&def_id];
                let llty = self.llvm_ty(ty);
                let (val, term) = self.emit_expr(init);
                if llty != "void" && !term {
                    let ptr = self.next_reg();
                    let _ = writeln!(self.fns, "  {} = alloca {}", ptr, llty);
                    if let Some(v) = val {
                        let _ = writeln!(self.fns, "  store {} {}, ptr {}", llty, v, ptr);
                    }
                    self.var_ptrs.insert(def_id, ptr);
                }
                term
            }
            Stmt::TupleDecl { init, .. } => {
                let (_, term) = self.emit_expr(init);
                term
            }
            Stmt::Return { value, .. } => {
                if let Some(e) = value {
                    let ety = self.tc.node_types[&e.id];
                    let llty = self.llvm_ty(ety);
                    let (val, term) = self.emit_expr(e);
                    if !term {
                        if llty == "void" {
                            let _ = writeln!(self.fns, "  ret void");
                        } else if let Some(v) = val {
                            let _ = writeln!(self.fns, "  ret {} {}", llty, v);
                        }
                    }
                } else {
                    let _ = writeln!(self.fns, "  ret void");
                }
                true
            }
            Stmt::Break { .. } => {
                if let Some((_, brk)) = self.loop_stack.last().cloned() {
                    let _ = writeln!(self.fns, "  br label %{}", brk);
                }
                true
            }
            Stmt::Continue { .. } => {
                if let Some((cont, _)) = self.loop_stack.last().cloned() {
                    let _ = writeln!(self.fns, "  br label %{}", cont);
                }
                true
            }
            Stmt::While { cond, body, .. } => {
                let cond_lbl = self.next_lbl("while_cond");
                let body_lbl = self.next_lbl("while_body");
                let exit_lbl = self.next_lbl("while_exit");
                let _ = writeln!(self.fns, "  br label %{}", cond_lbl);
                let _ = writeln!(self.fns, "{}:", cond_lbl);
                let (cv, _) = self.emit_expr(cond);
                let c = cv.unwrap_or_else(|| "0".to_owned());
                let _ = writeln!(
                    self.fns,
                    "  br i1 {}, label %{}, label %{}",
                    c, body_lbl, exit_lbl
                );
                let _ = writeln!(self.fns, "{}:", body_lbl);
                self.loop_stack.push((cond_lbl.clone(), exit_lbl.clone()));
                let (_, bterm) = self.emit_block(body);
                self.loop_stack.pop();
                if !bterm {
                    let _ = writeln!(self.fns, "  br label %{}", cond_lbl);
                }
                let _ = writeln!(self.fns, "{}:", exit_lbl);
                false
            }
            Stmt::Loop { body, .. } => {
                let body_lbl = self.next_lbl("loop_body");
                let exit_lbl = self.next_lbl("loop_exit");
                let _ = writeln!(self.fns, "  br label %{}", body_lbl);
                let _ = writeln!(self.fns, "{}:", body_lbl);
                self.loop_stack.push((body_lbl.clone(), exit_lbl.clone()));
                let (_, bterm) = self.emit_block(body);
                self.loop_stack.pop();
                if !bterm {
                    let _ = writeln!(self.fns, "  br label %{}", body_lbl);
                }
                let _ = writeln!(self.fns, "{}:", exit_lbl);
                false
            }
            Stmt::Expr { expr, .. } => self.emit_expr(expr).1,
            _ => false,
        }
    }

    fn emit_expr(&mut self, expr: &Expr) -> (Option<String>, bool) {
        match &expr.kind {
            ExprKind::Literal(lit) => match lit {
                Literal::Int(v) => (Some(v.to_string()), false),
                Literal::Float(v) => (Some(format!("{:?}", v)), false),
                Literal::Bool(b) => (Some(if *b { "1" } else { "0" }.to_owned()), false),
                Literal::Char(c) => (Some((*c as u32).to_string()), false),
                Literal::String(s) => {
                    let (g, len) = self.intern_str(s);
                    let r = self.next_reg();
                    let _ = writeln!(
                        self.fns,
                        "  {} = getelementptr [{} x i8], ptr {}, i64 0, i64 0",
                        r, len, g
                    );
                    (Some(r), false)
                }
                Literal::Unit => (None, false),
            },
            ExprKind::Var(_) => {
                let def_id = self.resolution.node_to_def[&expr.id];
                let ty = self.tc.node_types[&expr.id];
                let llty = self.llvm_ty(ty);
                if llty == "void" {
                    return (None, false);
                }
                if let Some(ptr) = self.var_ptrs.get(&def_id).cloned() {
                    let r = self.next_reg();
                    let _ = writeln!(self.fns, "  {} = load {}, ptr {}", r, llty, ptr);
                    (Some(r), false)
                } else {
                    (Some("0".to_owned()), false)
                }
            }
            ExprKind::Unary { op, expr: inner } => {
                let (v, term) = self.emit_expr(inner);
                if term {
                    return (None, true);
                }
                let Some(val) = v else {
                    return (None, false);
                };
                let ty = self.tc.node_types[&expr.id];
                let r = self.next_reg();
                match op {
                    UnaryOp::Neg => {
                        if self.llvm_ty(ty) == "double" {
                            let _ = writeln!(self.fns, "  {} = fneg double {}", r, val);
                        } else {
                            let _ = writeln!(self.fns, "  {} = sub i64 0, {}", r, val);
                        }
                        (Some(r), false)
                    }
                    UnaryOp::Not => {
                        let _ = writeln!(self.fns, "  {} = xor i1 {}, 1", r, val);
                        (Some(r), false)
                    }
                    _ => (Some(val), false),
                }
            }
            ExprKind::Binary { op, lhs, rhs } => {
                if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    return self.emit_logical(*op, lhs, rhs);
                }
                let (lv, lt) = self.emit_expr(lhs);
                if lt {
                    return (None, true);
                }
                let (rv, rt) = self.emit_expr(rhs);
                if rt {
                    return (None, true);
                }
                let l = lv.unwrap_or_else(|| "0".to_owned());
                let r = rv.unwrap_or_else(|| "0".to_owned());
                let lty = self.tc.node_types[&lhs.id];
                if lty == self.tc.types.string {
                    let cmp = self.next_reg();
                    let _ = writeln!(
                        self.fns,
                        "  {} = call i32 @strcmp(ptr {}, ptr {})",
                        cmp, l, r
                    );
                    let res = self.next_reg();
                    let inst = match op {
                        BinaryOp::Eq => format!("icmp eq i32 {}, 0", cmp),
                        BinaryOp::Ne => format!("icmp ne i32 {}, 0", cmp),
                        _ => unreachable!(),
                    };
                    let _ = writeln!(self.fns, "  {} = {}", res, inst);
                    return (Some(res), false);
                }
                let is_flt = self.llvm_ty(lty) == "double";
                let res = self.next_reg();
                let inst = match (op, is_flt) {
                    (BinaryOp::Add, false) => format!("add i64 {}, {}", l, r),
                    (BinaryOp::Add, true) => format!("fadd double {}, {}", l, r),
                    (BinaryOp::Sub, false) => format!("sub i64 {}, {}", l, r),
                    (BinaryOp::Sub, true) => format!("fsub double {}, {}", l, r),
                    (BinaryOp::Mul, false) => format!("mul i64 {}, {}", l, r),
                    (BinaryOp::Mul, true) => format!("fmul double {}, {}", l, r),
                    (BinaryOp::Div, false) => format!("sdiv i64 {}, {}", l, r),
                    (BinaryOp::Div, true) => format!("fdiv double {}, {}", l, r),
                    (BinaryOp::Rem, false) => format!("srem i64 {}, {}", l, r),
                    (BinaryOp::Eq, false) => {
                        format!("icmp eq {} {}, {}", self.llvm_ty(lty), l, r)
                    }
                    (BinaryOp::Eq, true) => format!("fcmp oeq double {}, {}", l, r),
                    (BinaryOp::Ne, false) => {
                        format!("icmp ne {} {}, {}", self.llvm_ty(lty), l, r)
                    }
                    (BinaryOp::Ne, true) => format!("fcmp one double {}, {}", l, r),
                    (BinaryOp::Lt, false) => format!("icmp slt i64 {}, {}", l, r),
                    (BinaryOp::Lt, true) => format!("fcmp olt double {}, {}", l, r),
                    (BinaryOp::Le, false) => format!("icmp sle i64 {}, {}", l, r),
                    (BinaryOp::Le, true) => format!("fcmp ole double {}, {}", l, r),
                    (BinaryOp::Gt, false) => format!("icmp sgt i64 {}, {}", l, r),
                    (BinaryOp::Gt, true) => format!("fcmp ogt double {}, {}", l, r),
                    (BinaryOp::Ge, false) => format!("icmp sge i64 {}, {}", l, r),
                    (BinaryOp::Ge, true) => format!("fcmp oge double {}, {}", l, r),
                    _ => format!("add i64 {}, {}", l, r),
                };
                let _ = writeln!(self.fns, "  {} = {}", res, inst);
                (Some(res), false)
            }
            ExprKind::Assign { op, target, value } => {
                let (rv, rt) = self.emit_expr(value);
                if rt {
                    return (None, true);
                }
                if let ExprKind::Var(_) = target.kind
                    && let Some(&dest) = self.resolution.node_to_def.get(&target.id)
                    && let Some(ptr) = self.var_ptrs.get(&dest).cloned()
                {
                    let llty = self.llvm_ty(self.tc.def_types[&dest]);
                    if let Some(mut v) = rv {
                        if *op != crate::ast::AssignOp::Assign {
                            if llty == "i64" {
                                let cur = self.next_reg();
                                let _ = writeln!(self.fns, "  {} = load i64, ptr {}", cur, ptr);
                                let nxt = self.next_reg();
                                let opc = match op {
                                    crate::ast::AssignOp::AddAssign => "add",
                                    crate::ast::AssignOp::SubAssign => "sub",
                                    crate::ast::AssignOp::MulAssign => "mul",
                                    crate::ast::AssignOp::DivAssign => "sdiv",
                                    crate::ast::AssignOp::RemAssign => "srem",
                                    crate::ast::AssignOp::Assign => unreachable!(),
                                };
                                let _ =
                                    writeln!(self.fns, "  {} = {} i64 {}, {}", nxt, opc, cur, v);
                                v = nxt;
                            } else if llty == "double" {
                                let cur = self.next_reg();
                                let _ = writeln!(self.fns, "  {} = load double, ptr {}", cur, ptr);
                                let nxt = self.next_reg();
                                let opc = match op {
                                    crate::ast::AssignOp::AddAssign => "fadd",
                                    crate::ast::AssignOp::SubAssign => "fsub",
                                    crate::ast::AssignOp::MulAssign => "fmul",
                                    crate::ast::AssignOp::DivAssign => "fdiv",
                                    crate::ast::AssignOp::RemAssign => unreachable!(),
                                    crate::ast::AssignOp::Assign => unreachable!(),
                                };
                                let _ =
                                    writeln!(self.fns, "  {} = {} double {}, {}", nxt, opc, cur, v);
                                v = nxt;
                            }
                        }
                        let _ = writeln!(self.fns, "  store {} {}, ptr {}", llty, v, ptr);
                    }
                }
                (None, false)
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let res_ty = self.tc.node_types[&expr.id];
                let llty = self.llvm_ty(res_ty);
                let res_ptr = if llty != "void" {
                    let p = self.next_reg();
                    let _ = writeln!(self.fns, "  {} = alloca {}", p, llty);
                    Some(p)
                } else {
                    None
                };
                let (cv, _) = self.emit_expr(cond);
                let then_lbl = self.next_lbl("then");
                let else_lbl = self.next_lbl("else");
                let merge_lbl = self.next_lbl("merge");
                let _ = writeln!(
                    self.fns,
                    "  br i1 {}, label %{}, label %{}",
                    cv.unwrap_or_else(|| "0".to_owned()),
                    then_lbl,
                    else_lbl
                );

                let _ = writeln!(self.fns, "{}:", then_lbl);
                let (tv, tt) = self.emit_block(then_block);
                if !tt {
                    if let (Some(p), Some(v)) = (&res_ptr, tv) {
                        let _ = writeln!(self.fns, "  store {} {}, ptr {}", llty, v, p);
                    }
                    let _ = writeln!(self.fns, "  br label %{}", merge_lbl);
                }

                let _ = writeln!(self.fns, "{}:", else_lbl);
                let et = if let Some(eb) = else_branch {
                    let (ev, eterm) = match eb {
                        ElseBranch::Block(b) => self.emit_block(b),
                        ElseBranch::If(e) => self.emit_expr(e),
                    };
                    if !eterm {
                        if let (Some(p), Some(v)) = (&res_ptr, ev) {
                            let _ = writeln!(self.fns, "  store {} {}, ptr {}", llty, v, p);
                        }
                        let _ = writeln!(self.fns, "  br label %{}", merge_lbl);
                    }
                    eterm
                } else {
                    let _ = writeln!(self.fns, "  br label %{}", merge_lbl);
                    false
                };

                if tt && et {
                    (None, true)
                } else {
                    let _ = writeln!(self.fns, "{}:", merge_lbl);
                    if let Some(p) = res_ptr {
                        let r = self.next_reg();
                        let _ = writeln!(self.fns, "  {} = load {}, ptr {}", r, llty, p);
                        (Some(r), false)
                    } else {
                        (None, false)
                    }
                }
            }
            ExprKind::Call { callee, args } => {
                if let ExprKind::Var(_) = callee.kind {
                    let def_id = self.resolution.node_to_def[&callee.id];
                    if self.resolution.def(def_id).kind == DefKind::BuiltinPrint {
                        let (av, term) = self.emit_expr(&args[0]);
                        if term {
                            return (None, true);
                        }
                        let aty = self.tc.node_types[&args[0].id];
                        let val = av.unwrap_or_else(|| "0".to_owned());
                        match self.tc.types.get(aty) {
                            Type::Int => {
                                let _ = writeln!(
                                    self.fns,
                                    "  call i32 (ptr, ...) @printf(ptr @.fmt_int, i64 {})",
                                    val
                                );
                            }
                            Type::Float => {
                                let _ = writeln!(
                                    self.fns,
                                    "  call i32 (ptr, ...) @printf(ptr @.fmt_flt, double {})",
                                    val
                                );
                            }
                            Type::String => {
                                let _ = writeln!(
                                    self.fns,
                                    "  call i32 (ptr, ...) @printf(ptr @.fmt_str, ptr {})",
                                    val
                                );
                            }
                            Type::Bool => {
                                let sel = self.next_reg();
                                let _ = writeln!(
                                    self.fns,
                                    "  {} = select i1 {}, ptr @.str_true, ptr @.str_false",
                                    sel, val
                                );
                                let _ = writeln!(
                                    self.fns,
                                    "  call i32 (ptr, ...) @printf(ptr @.fmt_str, ptr {})",
                                    sel
                                );
                            }
                            Type::Char => {
                                let c32 = self.next_reg();
                                let _ = writeln!(self.fns, "  {} = trunc i64 {} to i32", c32, val);
                                let _ = writeln!(
                                    self.fns,
                                    "  call i32 (ptr, ...) @printf(ptr @.fmt_char, i32 {})",
                                    c32
                                );
                            }
                            Type::Unit => {
                                let _ = writeln!(
                                    self.fns,
                                    "  call i32 (ptr, ...) @printf(ptr @.fmt_str, ptr @.str_unit)"
                                );
                            }
                            _ => {}
                        }
                        return (None, false);
                    }
                    if self.resolution.def(def_id).kind == DefKind::Function {
                        let mut c_args = Vec::new();
                        for a in args {
                            let (av, term) = self.emit_expr(a);
                            if term {
                                return (None, true);
                            }
                            let aty = self.tc.node_types[&a.id];
                            let llty = self.llvm_ty(aty);
                            if llty != "void" {
                                c_args.push(format!(
                                    "{} {}",
                                    llty,
                                    av.unwrap_or_else(|| "0".to_owned())
                                ));
                            }
                        }
                        let rty = self.llvm_ty(self.tc.node_types[&expr.id]);
                        let fname = format!("swan_fn_{}", def_id.0);
                        if rty == "void" {
                            let _ =
                                writeln!(self.fns, "  call void @{}({})", fname, c_args.join(", "));
                            return (None, false);
                        } else {
                            let r = self.next_reg();
                            let _ = writeln!(
                                self.fns,
                                "  {} = call {} @{}({})",
                                r,
                                rty,
                                fname,
                                c_args.join(", ")
                            );
                            return (Some(r), false);
                        }
                    }
                }
                (None, false)
            }
            _ => (None, false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_valid_llvm_ir_for_factorial_and_while() {
        let src = r#"fn factorial(n: Int) -> Int {
    if n <= 1 {
        return 1
    }
    n * factorial(n - 1)
}

fn main() {
    mut i := 0
    while i < 3 {
        i += 1
    }
    print(factorial(5))
}
"#;
        let mut sm = SourceMap::new();
        let fid = sm.add_file("fact.swan", src);
        let mut interner = StringInterner::new();
        let mut diags = DiagnosticBag::new();
        let tokens = lex(fid, src, &mut interner, &mut diags);
        let (prog, _) = parse_with_id_start(&tokens, &mut interner, &mut diags, 0);
        let res = resolve_program(&prog, &mut interner, &mut diags);
        let tc = typecheck_program(&prog, &res, &interner, &mut diags);
        assert!(!diags.has_errors());

        let ir = emit_llvm_ir(&prog, &res, &tc, &interner);
        assert!(ir.contains("define i64 @swan_fn_"));
        assert!(ir.contains("define i32 @main()"));
        assert!(ir.contains("icmp sle i64"));
        assert!(ir.contains("while_cond_"));
        assert!(ir.contains("call i32 (ptr, ...) @printf"));
    }
}
