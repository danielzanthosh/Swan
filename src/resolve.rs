use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::diagnostics::{Diagnostic, DiagnosticBag};
use crate::source::{Span, StringInterner, Symbol};
use crate::stdlib::{StdFnSig, module_functions};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct DefId(pub u32);

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DefKind {
    Function,
    Method,
    Struct,
    Enum,
    EnumVariant,
    Trait,
    Module,
    StdBuiltin { sig: &'static StdFnSig },
    BuiltinPrint,
    BuiltinAssert,
    BuiltinPanic,
    Param { mode: ParamMode },
    Local { mutable: bool },
}

#[derive(Debug, Clone)]
pub struct DefInfo {
    pub id: DefId,
    pub name: Symbol,
    pub kind: DefKind,
    pub span: Span,
}

#[derive(Debug, Default)]
pub struct ResolutionMap {
    pub defs: Vec<DefInfo>,
    pub node_to_def: HashMap<NodeId, DefId>,
    pub functions_by_name: HashMap<Symbol, DefId>,
    pub types_by_name: HashMap<Symbol, DefId>,
    pub traits_by_name: HashMap<Symbol, DefId>,
    /// `(type_def_id, method_name) -> method_def_id`
    pub methods: HashMap<(DefId, Symbol), DefId>,
    /// `(type_def_id, trait_name)` for `impl Trait for Type`
    pub trait_impls: HashSet<(DefId, Symbol)>,
    /// `type_def_id -> drop_method_def_id` for `impl Drop for Type`
    pub drop_impls: HashMap<DefId, DefId>,
    /// `(enum_def_id, variant_name) -> variant_def_id`
    pub enum_variants: HashMap<(DefId, Symbol), DefId>,
    /// `(module_def_id, item_name) -> (item_def_id, is_pub)`
    pub module_exports: HashMap<(DefId, Symbol), (DefId, bool)>,
    /// `variant_name -> (enum_def_id, variant_def_id)` for prelude `Option` / `Result`
    pub prelude_variants: HashMap<Symbol, (DefId, DefId)>,
    /// `(fn_def_id) -> param modes`
    pub fn_param_modes: HashMap<DefId, Vec<ParamMode>>,
    pub option_def: Option<DefId>,
    pub result_def: Option<DefId>,
    pub map_def: Option<DefId>,
    pub set_def: Option<DefId>,
    pub builtin_print: Option<DefId>,
}

impl ResolutionMap {
    pub fn def(&self, id: DefId) -> &DefInfo {
        &self.defs[id.0 as usize]
    }
}

pub fn resolve_program(
    program: &Program,
    interner: &mut StringInterner,
    diags: &mut DiagnosticBag,
) -> ResolutionMap {
    let underscore_sym = interner.intern("_");
    let mut resolver = Resolver {
        map: ResolutionMap::default(),
        scopes: Vec::new(),
        loop_depth: 0,
        fn_boundaries: Vec::new(),
        underscore_sym,
        diags,
        interner,
    };
    resolver.resolve(program);
    resolver.map
}

struct Resolver<'a> {
    map: ResolutionMap,
    scopes: Vec<HashMap<Symbol, DefId>>,
    loop_depth: usize,
    fn_boundaries: Vec<usize>,
    underscore_sym: Symbol,
    diags: &'a mut DiagnosticBag,
    interner: &'a mut StringInterner,
}

impl<'a> Resolver<'a> {
    fn alloc_def(&mut self, name: Symbol, kind: DefKind, span: Span) -> DefId {
        let id = DefId(self.map.defs.len() as u32);
        self.map.defs.push(DefInfo {
            id,
            name,
            kind,
            span,
        });
        id
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn declare_in_current_scope(
        &mut self,
        node_id: NodeId,
        name: Symbol,
        kind: DefKind,
        span: Span,
    ) -> DefId {
        if self.interner.resolve(name) == "_" {
            let def_id = self.alloc_def(name, kind, span);
            self.map.node_to_def.insert(node_id, def_id);
            return def_id;
        }
        if let Some(current) = self.scopes.last()
            && let Some(&prev_id) = current.get(&name)
        {
            let prev_span = self.map.def(prev_id).span;
            let name_str = self.interner.resolve(name).to_owned();
            self.diags.push(
                Diagnostic::error(
                    "E0201",
                    format!("cannot redeclare `{}` in the same scope", name_str),
                    span,
                )
                .with_label("redeclared here")
                .with_note(prev_span, "previous declaration here"),
            );
            return prev_id;
        }
        let def_id = self.alloc_def(name, kind, span);
        if let Some(current) = self.scopes.last_mut() {
            current.insert(name, def_id);
        }
        self.map.node_to_def.insert(node_id, def_id);
        def_id
    }

    fn lookup(&self, name: Symbol) -> Option<DefId> {
        let boundary = self.fn_boundaries.last().copied();
        for (idx, scope) in self.scopes.iter().enumerate().rev() {
            if let Some(b) = boundary
                && idx != 0
                && idx < b
            {
                continue;
            }
            if let Some(&id) = scope.get(&name) {
                return Some(id);
            }
        }
        None
    }

    fn lookup_hidden(&self, name: Symbol) -> Option<DefId> {
        let b = *self.fn_boundaries.last()?;
        for idx in (1..b.min(self.scopes.len())).rev() {
            if let Some(&id) = self.scopes[idx].get(&name) {
                return Some(id);
            }
        }
        None
    }

    fn resolve(&mut self, program: &Program) {
        self.push_scope(); // global scope

        let print_sym = self.interner.intern("print");
        let print_id = self.alloc_def(
            print_sym,
            DefKind::BuiltinPrint,
            Span::new(crate::source::FileId(0), 0, 0),
        );
        self.scopes[0].insert(print_sym, print_id);
        self.map.builtin_print = Some(print_id);

        for (bname, bkind) in [
            ("assert", DefKind::BuiltinAssert),
            ("panic", DefKind::BuiltinPanic),
        ] {
            let bsym = self.interner.intern(bname);
            let bid = self.alloc_def(bsym, bkind, Span::new(crate::source::FileId(0), 0, 0));
            self.scopes[0].insert(bsym, bid);
        }

        // Prelude enums: Option<T> and Result<T, E>
        let dummy_span = Span::new(crate::source::FileId(0), 0, 0);
        let opt_sym = self.interner.intern("Option");
        let opt_def = self.alloc_def(opt_sym, DefKind::Enum, dummy_span);
        self.scopes[0].insert(opt_sym, opt_def);
        self.map.types_by_name.insert(opt_sym, opt_def);
        self.map.option_def = Some(opt_def);
        for vname in ["Some", "None"] {
            let vsym = self.interner.intern(vname);
            let vdef = self.alloc_def(vsym, DefKind::EnumVariant, dummy_span);
            self.map.enum_variants.insert((opt_def, vsym), vdef);
            self.map.prelude_variants.insert(vsym, (opt_def, vdef));
            self.scopes[0].insert(vsym, vdef);
        }

        let res_sym = self.interner.intern("Result");
        let res_def = self.alloc_def(res_sym, DefKind::Enum, dummy_span);
        self.scopes[0].insert(res_sym, res_def);
        self.map.types_by_name.insert(res_sym, res_def);
        self.map.result_def = Some(res_def);

        let map_sym = self.interner.intern("Map");
        let map_def = self.alloc_def(map_sym, DefKind::Struct, dummy_span);
        self.scopes[0].insert(map_sym, map_def);
        self.map.types_by_name.insert(map_sym, map_def);
        self.map.map_def = Some(map_def);

        let set_sym = self.interner.intern("Set");
        let set_def = self.alloc_def(set_sym, DefKind::Struct, dummy_span);
        self.scopes[0].insert(set_sym, set_def);
        self.map.types_by_name.insert(set_sym, set_def);
        self.map.set_def = Some(set_def);
        for vname in ["Ok", "Err"] {
            let vsym = self.interner.intern(vname);
            let vdef = self.alloc_def(vsym, DefKind::EnumVariant, dummy_span);
            self.map.enum_variants.insert((res_def, vsym), vdef);
            self.map.prelude_variants.insert(vsym, (res_def, vdef));
            self.scopes[0].insert(vsym, vdef);
        }

        // Pass 1: register all top-level functions, structs, and enums
        for item in &program.items {
            match item {
                Item::Function(func) => {
                    if let Some(&prev_id) = self.scopes[0].get(&func.name) {
                        let prev_span = self.map.def(prev_id).span;
                        let name_str = self.interner.resolve(func.name).to_owned();
                        let mut diag = Diagnostic::error(
                            "E0201",
                            format!("duplicate function definition `{}`", name_str),
                            func.name_span,
                        );
                        if prev_id != print_id {
                            diag = diag.with_note(prev_span, "previous definition here");
                        }
                        self.diags.push(diag);
                        continue;
                    }
                    let def_id = self.alloc_def(func.name, DefKind::Function, func.name_span);
                    self.scopes[0].insert(func.name, def_id);
                    self.map.node_to_def.insert(func.id, def_id);
                    self.map.functions_by_name.insert(func.name, def_id);
                    self.map
                        .fn_param_modes
                        .insert(def_id, func.params.iter().map(|p| p.mode).collect());
                }
                Item::Struct(s) => {
                    if let Some(&prev_id) = self.map.types_by_name.get(&s.name) {
                        let prev_span = self.map.def(prev_id).span;
                        let name_str = self.interner.resolve(s.name).to_owned();
                        self.diags.push(
                            Diagnostic::error(
                                "E0201",
                                format!("duplicate type definition `{}`", name_str),
                                s.name_span,
                            )
                            .with_note(prev_span, "previous definition here"),
                        );
                        continue;
                    }
                    let def_id = self.alloc_def(s.name, DefKind::Struct, s.name_span);
                    self.scopes[0].insert(s.name, def_id);
                    self.map.node_to_def.insert(s.id, def_id);
                    self.map.types_by_name.insert(s.name, def_id);
                }
                Item::Enum(e) => {
                    if let Some(&prev_id) = self.map.types_by_name.get(&e.name) {
                        let prev_span = self.map.def(prev_id).span;
                        let name_str = self.interner.resolve(e.name).to_owned();
                        self.diags.push(
                            Diagnostic::error(
                                "E0201",
                                format!("duplicate type definition `{}`", name_str),
                                e.name_span,
                            )
                            .with_note(prev_span, "previous definition here"),
                        );
                        continue;
                    }
                    let enum_def = self.alloc_def(e.name, DefKind::Enum, e.name_span);
                    self.scopes[0].insert(e.name, enum_def);
                    self.map.node_to_def.insert(e.id, enum_def);
                    self.map.types_by_name.insert(e.name, enum_def);

                    for v in &e.variants {
                        if let Some(&prev_v) = self.map.enum_variants.get(&(enum_def, v.name)) {
                            let prev_span = self.map.def(prev_v).span;
                            let v_str = self.interner.resolve(v.name).to_owned();
                            self.diags.push(
                                Diagnostic::error(
                                    "E0201",
                                    format!("duplicate enum variant `{}`", v_str),
                                    v.name_span,
                                )
                                .with_note(prev_span, "previous variant here"),
                            );
                            continue;
                        }
                        let v_def = self.alloc_def(v.name, DefKind::EnumVariant, v.name_span);
                        self.map.node_to_def.insert(v.id, v_def);
                        self.map.enum_variants.insert((enum_def, v.name), v_def);
                    }
                }
                Item::Trait(t) => {
                    let def_id = self.alloc_def(t.name, DefKind::Trait, t.name_span);
                    self.map.node_to_def.insert(t.id, def_id);
                    self.map.traits_by_name.insert(t.name, def_id);
                }
                Item::Impl(_) => {}
                Item::Import(imp) => {
                    let mod_name = imp
                        .alias
                        .unwrap_or_else(|| *imp.path.last().expect("non-empty import path"));
                    if let Some(&prev_id) = self.scopes[0].get(&mod_name) {
                        let prev_span = self.map.def(prev_id).span;
                        let m_str = self.interner.resolve(mod_name).to_owned();
                        self.diags.push(
                            Diagnostic::error(
                                "E0201",
                                format!("cannot redeclare `{}` in the same scope", m_str),
                                imp.span,
                            )
                            .with_note(prev_span, "previous import here"),
                        );
                        continue;
                    }
                    let mod_def = self.alloc_def(mod_name, DefKind::Module, imp.span);
                    self.scopes[0].insert(mod_name, mod_def);
                    self.map.node_to_def.insert(imp.id, mod_def);

                    if imp.path.len() == 2 && self.interner.resolve(imp.path[0]) == "std" {
                        let sub_name = self.interner.resolve(imp.path[1]).to_owned();
                        if let Some(sigs) = module_functions(&sub_name) {
                            for sig in sigs {
                                let fsym = self.interner.intern(sig.name);
                                let fdef =
                                    self.alloc_def(fsym, DefKind::StdBuiltin { sig }, imp.span);
                                self.map
                                    .module_exports
                                    .insert((mod_def, fsym), (fdef, true));
                                self.map
                                    .fn_param_modes
                                    .insert(fdef, vec![ParamMode::Borrow; sig.params.len()]);
                            }
                        }
                        continue;
                    }

                    for sub in &imp.items {
                        if let Item::Function(f) = sub {
                            let fdef = self.alloc_def(f.name, DefKind::Function, f.name_span);
                            self.map.node_to_def.insert(f.id, fdef);
                            self.map
                                .module_exports
                                .insert((mod_def, f.name), (fdef, f.is_pub));
                            self.map
                                .fn_param_modes
                                .insert(fdef, f.params.iter().map(|p| p.mode).collect());
                        }
                    }
                }
            }
        }

        // Pass 1.5: register impl methods
        for item in &program.items {
            if let Item::Impl(imp) = item {
                let Some(&target_def) = self.map.types_by_name.get(&imp.target) else {
                    let t_str = self.interner.resolve(imp.target).to_owned();
                    self.diags.push(Diagnostic::error(
                        "E0200",
                        format!("cannot find type `{}` in this scope", t_str),
                        imp.target_span,
                    ));
                    continue;
                };
                self.map.node_to_def.insert(imp.id, target_def);
                let is_drop_trait = if let Some(tn) = imp.trait_name {
                    let tname = self.interner.resolve(tn).to_owned();
                    self.map.trait_impls.insert((target_def, tn));
                    if tname == "Drop" {
                        true
                    } else {
                        if !self.map.traits_by_name.contains_key(&tn) {
                            self.diags.push(Diagnostic::error(
                                "E0200",
                                format!("cannot find trait `{}` in this scope", tname),
                                imp.trait_span.unwrap_or(imp.span),
                            ));
                        }
                        false
                    }
                } else {
                    false
                };
                for method in &imp.methods {
                    if let Some(&prev_m) = self.map.methods.get(&(target_def, method.name)) {
                        let prev_span = self.map.def(prev_m).span;
                        let m_str = self.interner.resolve(method.name).to_owned();
                        self.diags.push(
                            Diagnostic::error(
                                "E0201",
                                format!("duplicate method `{}`", m_str),
                                method.name_span,
                            )
                            .with_note(prev_span, "previous definition here"),
                        );
                        continue;
                    }
                    let m_def = self.alloc_def(method.name, DefKind::Method, method.name_span);
                    self.map.node_to_def.insert(method.id, m_def);
                    self.map.methods.insert((target_def, method.name), m_def);
                    self.map
                        .fn_param_modes
                        .insert(m_def, method.params.iter().map(|p| p.mode).collect());
                    if is_drop_trait && self.interner.resolve(method.name) == "drop" {
                        self.map.drop_impls.insert(target_def, m_def);
                    }
                }
            }
        }

        // Pass 2: resolve function and method bodies
        for item in &program.items {
            match item {
                Item::Function(func) => self.resolve_function(func),
                Item::Impl(imp) => {
                    for method in &imp.methods {
                        self.resolve_function(method);
                    }
                }
                Item::Struct(_) | Item::Enum(_) | Item::Trait(_) => {}
                Item::Import(imp) => {
                    self.push_scope();
                    // Allow functions inside the imported module to call each other
                    if let Some(&mod_def) = self.map.node_to_def.get(&imp.id) {
                        for sub in &imp.items {
                            if let Item::Function(f) = sub
                                && let Some(&(fdef, _)) =
                                    self.map.module_exports.get(&(mod_def, f.name))
                            {
                                self.scopes.last_mut().unwrap().insert(f.name, fdef);
                            }
                        }
                    }
                    for sub in &imp.items {
                        if let Item::Function(f) = sub {
                            self.resolve_function(f);
                        }
                    }
                    self.pop_scope();
                }
            }
        }

        self.pop_scope();
    }

    fn resolve_function(&mut self, func: &FnDecl) {
        self.push_scope();
        for param in &func.params {
            self.declare_in_current_scope(
                param.id,
                param.name,
                DefKind::Param { mode: param.mode },
                param.span,
            );
        }
        self.resolve_block_inner(&func.body);
        self.pop_scope();
    }

    fn resolve_block(&mut self, block: &Block) {
        self.push_scope();
        self.resolve_block_inner(block);
        self.pop_scope();
    }

    fn resolve_block_inner(&mut self, block: &Block) {
        for stmt in &block.stmts {
            self.resolve_stmt(stmt);
        }
        if let Some(tail) = &block.tail {
            self.resolve_expr(tail);
        }
    }

    fn resolve_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::VarDecl {
                id,
                mutable,
                name,
                name_span,
                init,
                ..
            } => {
                self.resolve_expr(init);
                self.declare_in_current_scope(
                    *id,
                    *name,
                    DefKind::Local { mutable: *mutable },
                    *name_span,
                );
            }
            Stmt::TupleDecl { bindings, init, .. } => {
                self.resolve_expr(init);
                for b in bindings {
                    self.declare_in_current_scope(
                        b.id,
                        b.name,
                        DefKind::Local { mutable: b.mutable },
                        b.span,
                    );
                }
            }
            Stmt::Return { value, .. } => {
                if let Some(expr) = value {
                    self.resolve_expr(expr);
                }
            }
            Stmt::Break { span, .. } => {
                if self.loop_depth == 0 {
                    self.diags.push(Diagnostic::error(
                        "E0202",
                        "`break` cannot be used outside of a loop",
                        *span,
                    ));
                }
            }
            Stmt::Continue { span, .. } => {
                if self.loop_depth == 0 {
                    self.diags.push(Diagnostic::error(
                        "E0202",
                        "`continue` cannot be used outside of a loop",
                        *span,
                    ));
                }
            }
            Stmt::While { cond, body, .. } => {
                self.resolve_expr(cond);
                self.loop_depth += 1;
                self.resolve_block(body);
                self.loop_depth -= 1;
            }
            Stmt::Loop { body, .. } => {
                self.loop_depth += 1;
                self.resolve_block(body);
                self.loop_depth -= 1;
            }
            Stmt::For {
                var_id,
                var_name,
                var_span,
                iter,
                body,
                ..
            } => {
                self.resolve_expr(iter);
                self.push_scope();
                self.declare_in_current_scope(
                    *var_id,
                    *var_name,
                    DefKind::Local { mutable: false },
                    *var_span,
                );
                self.loop_depth += 1;
                self.resolve_block_inner(body);
                self.loop_depth -= 1;
                self.pop_scope();
            }
            Stmt::Expr { expr, .. } => {
                self.resolve_expr(expr);
            }
            Stmt::FnDecl { decl, .. } => {
                self.resolve_nested_function(decl);
            }
        }
    }

    fn resolve_nested_function(&mut self, decl: &FnDecl) {
        let def_id =
            self.declare_in_current_scope(decl.id, decl.name, DefKind::Function, decl.name_span);
        self.map.node_to_def.insert(decl.id, def_id);
        self.map
            .fn_param_modes
            .insert(def_id, decl.params.iter().map(|p| p.mode).collect());
        let siblings: Vec<(Symbol, DefId)> = self.scopes[1..]
            .iter()
            .rev()
            .flat_map(|scope| scope.iter())
            .filter(|(_, def_id)| self.map.def(**def_id).kind == DefKind::Function)
            .map(|(sym, def_id)| (*sym, *def_id))
            .collect();
        let boundary = self.scopes.len();
        self.fn_boundaries.push(boundary);
        let prev_loop_depth = self.loop_depth;
        self.loop_depth = 0;
        self.push_scope();
        for param in &decl.params {
            self.declare_in_current_scope(
                param.id,
                param.name,
                DefKind::Param { mode: param.mode },
                param.span,
            );
        }
        if let Some(current) = self.scopes.last_mut() {
            for (sym, sibling_def) in siblings {
                current.entry(sym).or_insert(sibling_def);
            }
            current.entry(decl.name).or_insert(def_id);
        }
        self.resolve_block_inner(&decl.body);
        self.pop_scope();
        self.loop_depth = prev_loop_depth;
        self.fn_boundaries.pop();
    }

    fn resolve_expr(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Literal(_) => {}
            ExprKind::Var(sym) => {
                if let Some(def_id) = self.lookup(*sym) {
                    self.map.node_to_def.insert(expr.id, def_id);
                } else if self.lookup_hidden(*sym).is_some() {
                    let name_str = self.interner.resolve(*sym).to_owned();
                    self.diags.push(Diagnostic::error(
                        "E0205",
                        format!(
                            "cannot capture `{}` from an enclosing scope inside a nested function",
                            name_str
                        ),
                        expr.span,
                    ));
                } else {
                    let name_str = self.interner.resolve(*sym).to_owned();
                    self.diags.push(Diagnostic::error(
                        "E0200",
                        format!("cannot find value `{}` in this scope", name_str),
                        expr.span,
                    ));
                }
            }
            ExprKind::StringInterp(parts) => {
                for part in parts {
                    if let InterpPart::Expr(e) = part {
                        self.resolve_expr(e);
                    }
                }
            }
            ExprKind::Unary { expr: inner, .. }
            | ExprKind::Cast { expr: inner, .. }
            | ExprKind::Try(inner) => self.resolve_expr(inner),
            ExprKind::Binary { lhs, rhs, .. } => {
                self.resolve_expr(lhs);
                self.resolve_expr(rhs);
            }
            ExprKind::Assign { target, value, .. } => {
                self.resolve_expr(target);
                self.resolve_expr(value);
            }
            ExprKind::Call { callee, args } => {
                self.resolve_expr(callee);
                for arg in args {
                    self.resolve_expr(arg);
                }
            }
            ExprKind::Pipe { lhs, rhs } => {
                self.resolve_expr(lhs);
                self.resolve_expr(rhs);
            }
            ExprKind::Closure { params, body } => {
                self.push_scope();
                for p in params {
                    self.declare_in_current_scope(
                        p.id,
                        p.name,
                        DefKind::Param {
                            mode: ParamMode::Borrow,
                        },
                        p.span,
                    );
                }
                self.resolve_expr(body);
                self.pop_scope();
            }
            ExprKind::FieldAccess { object, .. } => {
                self.resolve_expr(object);
            }
            ExprKind::Index { target, index } => {
                self.resolve_expr(target);
                self.resolve_expr(index);
            }
            ExprKind::TupleIndex { target, .. } => {
                self.resolve_expr(target);
            }
            ExprKind::ArrayLit(elems) | ExprKind::TupleLit(elems) | ExprKind::SetLit(elems) => {
                for e in elems {
                    self.resolve_expr(e);
                }
            }
            ExprKind::MapLit(pairs) => {
                for (k, v) in pairs {
                    self.resolve_expr(k);
                    self.resolve_expr(v);
                }
            }
            ExprKind::StructLit {
                name,
                name_span,
                fields,
                ..
            } => {
                if let Some(&def_id) = self.map.types_by_name.get(name) {
                    self.map.node_to_def.insert(expr.id, def_id);
                } else {
                    let name_str = self.interner.resolve(*name).to_owned();
                    self.diags.push(Diagnostic::error(
                        "E0200",
                        format!("cannot find struct `{}` in this scope", name_str),
                        *name_span,
                    ));
                }
                for f in fields {
                    self.resolve_expr(&f.value);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.resolve_expr(scrutinee);
                for arm in arms {
                    self.push_scope();
                    self.resolve_pattern(&arm.pattern);
                    self.resolve_expr(&arm.body);
                    self.pop_scope();
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.resolve_expr(cond);
                self.resolve_block(then_block);
                if let Some(eb) = else_branch {
                    match eb {
                        ElseBranch::Block(b) => self.resolve_block(b),
                        ElseBranch::If(e) => self.resolve_expr(e),
                    }
                }
            }
            ExprKind::IfLet {
                pattern,
                expr: scrut,
                then_block,
                else_branch,
            } => {
                self.resolve_expr(scrut);
                self.push_scope();
                self.resolve_pattern(pattern);
                self.resolve_block(then_block);
                self.pop_scope();
                if let Some(eb) = else_branch {
                    match eb {
                        ElseBranch::Block(b) => self.resolve_block(b),
                        ElseBranch::If(e) => self.resolve_expr(e),
                    }
                }
            }
            ExprKind::Block(b) | ExprKind::Unsafe(b) | ExprKind::Async(b) => {
                self.resolve_block(b);
            }
            ExprKind::Await(inner) => self.resolve_expr(inner),
        }
    }

    fn resolve_pattern(&mut self, pattern: &Pattern) {
        match pattern {
            Pattern::Wildcard(_) | Pattern::Literal(_, _) => {}
            Pattern::Binding { id, name, span } => {
                if *name != self.underscore_sym {
                    if let Some(&(_, vdef)) = self.map.prelude_variants.get(name) {
                        self.map.node_to_def.insert(*id, vdef);
                    } else {
                        self.declare_in_current_scope(
                            *id,
                            *name,
                            DefKind::Local { mutable: false },
                            *span,
                        );
                    }
                }
            }
            Pattern::Constructor {
                id,
                name,
                name_span,
                bindings,
                ..
            } => {
                if let Some(&(_, vdef)) = self.map.prelude_variants.get(name) {
                    self.map.node_to_def.insert(*id, vdef);
                } else {
                    let n_str = self.interner.resolve(*name).to_owned();
                    self.diags.push(Diagnostic::error(
                        "E0200",
                        format!("cannot find constructor `{}` in this scope", n_str),
                        *name_span,
                    ));
                }
                for b in bindings {
                    self.resolve_pattern(b);
                }
            }
            Pattern::EnumVariant {
                id,
                enum_name,
                enum_span,
                variant,
                variant_span,
                bindings,
                ..
            } => {
                if let Some(&enum_def) = self.map.types_by_name.get(enum_name) {
                    if let Some(&var_def) = self.map.enum_variants.get(&(enum_def, *variant)) {
                        self.map.node_to_def.insert(*id, var_def);
                    } else {
                        let e_str = self.interner.resolve(*enum_name).to_owned();
                        let v_str = self.interner.resolve(*variant).to_owned();
                        self.diags.push(Diagnostic::error(
                            "E0200",
                            format!("no variant `{}` on enum `{}`", v_str, e_str),
                            *variant_span,
                        ));
                    }
                } else {
                    let e_str = self.interner.resolve(*enum_name).to_owned();
                    self.diags.push(Diagnostic::error(
                        "E0200",
                        format!("cannot find enum `{}` in this scope", e_str),
                        *enum_span,
                    ));
                }
                for b in bindings {
                    self.resolve_pattern(b);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;
    use crate::parser::parse;
    use crate::source::SourceMap;

    fn check_resolve(src: &str) -> DiagnosticBag {
        let mut sm = SourceMap::new();
        let fid = sm.add_file("test.swan", src);
        let mut interner = StringInterner::new();
        let mut diags = DiagnosticBag::new();
        let tokens = lex(fid, src, &mut interner, &mut diags);
        let prog = parse(&tokens, &mut interner, &mut diags);
        let _res = resolve_program(&prog, &mut interner, &mut diags);
        diags
    }

    #[test]
    fn resolves_mutual_recursion() {
        let src = r#"fn a(n: Int) -> Int {
    if n <= 0 {
        return 0
    }
    b(n - 1)
}

fn b(n: Int) -> Int {
    a(n)
}

fn main() {
    print(a(3))
}
"#;
        let diags = check_resolve(src);
        assert!(!diags.has_errors());
    }

    #[test]
    fn rejects_same_scope_redeclaration() {
        let src = "fn main() {\n    x := 1\n    x := 2\n}\n";
        let diags = check_resolve(src);
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0201");
    }

    #[test]
    fn allows_inner_scope_shadowing() {
        let src =
            "fn main() {\n    x := 1\n    if true {\n        x := 2\n        print(x)\n    }\n}\n";
        let diags = check_resolve(src);
        assert!(!diags.has_errors());
    }

    #[test]
    fn rejects_break_outside_loop() {
        let src = "fn main() {\n    break\n}\n";
        let diags = check_resolve(src);
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0202");
    }
}
