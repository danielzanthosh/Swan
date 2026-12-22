use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::diagnostics::{Diagnostic, DiagnosticBag};
use crate::resolve::{DefId, DefKind, ResolutionMap};
use crate::source::{Span, StringInterner, Symbol};
use crate::stdlib::StdType;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TypeId(pub u32);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    Int,
    Float,
    Bool,
    Char,
    String,
    Unit,
    Never,
    Range,
    Array(TypeId),
    Tuple(Vec<TypeId>),
    Map(TypeId, TypeId),
    Set(TypeId),
    Struct(DefId),
    Enum(DefId),
    Applied { base: DefId, args: Vec<TypeId> },
    TypeParam(Symbol),
    Function { params: Vec<TypeId>, ret: TypeId },
    Ref { mutable: bool, inner: TypeId },
    Future(TypeId),
    Error,
}

#[derive(Debug)]
pub struct TypeTable {
    types: Vec<Type>,
    pub int: TypeId,
    pub float: TypeId,
    pub bool: TypeId,
    pub char: TypeId,
    pub string: TypeId,
    pub unit: TypeId,
    pub never: TypeId,
    pub range: TypeId,
    pub error: TypeId,
}

impl Default for TypeTable {
    fn default() -> Self {
        Self::new()
    }
}

impl TypeTable {
    pub fn new() -> Self {
        let mut types = Vec::new();
        let mut push = |t: Type| {
            let id = TypeId(types.len() as u32);
            types.push(t);
            id
        };
        let int = push(Type::Int);
        let float = push(Type::Float);
        let bool = push(Type::Bool);
        let char = push(Type::Char);
        let string = push(Type::String);
        let unit = push(Type::Unit);
        let never = push(Type::Never);
        let range = push(Type::Range);
        let error = push(Type::Error);
        Self {
            types,
            int,
            float,
            bool,
            char,
            string,
            unit,
            never,
            range,
            error,
        }
    }

    pub fn alloc(&mut self, ty: Type) -> TypeId {
        if let Some(idx) = self.types.iter().position(|t| t == &ty) {
            return TypeId(idx as u32);
        }
        let id = TypeId(self.types.len() as u32);
        self.types.push(ty);
        id
    }

    pub fn get(&self, id: TypeId) -> &Type {
        &self.types[id.0 as usize]
    }

    pub fn format(
        &self,
        id: TypeId,
        resolution: &ResolutionMap,
        interner: &StringInterner,
    ) -> String {
        match self.get(id) {
            Type::Int => "Int".into(),
            Type::Float => "Float".into(),
            Type::Bool => "Bool".into(),
            Type::Char => "Char".into(),
            Type::String => "String".into(),
            Type::Unit => "Unit".into(),
            Type::Never => "Never".into(),
            Type::Range => "Range".into(),
            Type::Array(elem) => format!("[{}]", self.format(*elem, resolution, interner)),
            Type::Tuple(elems) => {
                let ps: Vec<String> = elems
                    .iter()
                    .map(|e| self.format(*e, resolution, interner))
                    .collect();
                format!("({})", ps.join(", "))
            }
            Type::Error => "<error>".into(),
            Type::Struct(def_id) | Type::Enum(def_id) => {
                interner.resolve(resolution.def(*def_id).name).to_owned()
            }
            Type::Applied { base, args } => {
                let bname = interner.resolve(resolution.def(*base).name);
                let as_: Vec<String> = args
                    .iter()
                    .map(|a| self.format(*a, resolution, interner))
                    .collect();
                format!("{}<{}>", bname, as_.join(", "))
            }
            Type::TypeParam(sym) => interner.resolve(*sym).to_owned(),
            Type::Function { params, ret } => {
                let ps: Vec<String> = params
                    .iter()
                    .map(|p| self.format(*p, resolution, interner))
                    .collect();
                format!(
                    "({}) -> {}",
                    ps.join(", "),
                    self.format(*ret, resolution, interner)
                )
            }
            Type::Ref { mutable, inner } => {
                if *mutable {
                    format!("&mut {}", self.format(*inner, resolution, interner))
                } else {
                    format!("&{}", self.format(*inner, resolution, interner))
                }
            }
            Type::Future(inner) => format!("Future<{}>", self.format(*inner, resolution, interner)),
            Type::Map(k, v) => format!(
                "Map<{}, {}>",
                self.format(*k, resolution, interner),
                self.format(*v, resolution, interner)
            ),
            Type::Set(t) => format!("Set<{}>", self.format(*t, resolution, interner)),
        }
    }
}

#[derive(Debug)]
pub struct TypeCheckResult {
    pub types: TypeTable,
    pub def_types: HashMap<DefId, TypeId>,
    pub node_types: HashMap<NodeId, TypeId>,
    pub struct_fields: HashMap<DefId, Vec<(Symbol, TypeId)>>,
    pub enum_variants: HashMap<DefId, Vec<(Symbol, DefId, Vec<TypeId>)>>,
    pub generic_params: HashMap<DefId, Vec<Symbol>>,
}

pub fn typecheck_program(
    program: &Program,
    resolution: &ResolutionMap,
    interner: &StringInterner,
    diags: &mut DiagnosticBag,
) -> TypeCheckResult {
    let mut checker = TypeChecker {
        types: TypeTable::new(),
        def_types: HashMap::new(),
        node_types: HashMap::new(),
        struct_fields: HashMap::new(),
        enum_variants: HashMap::new(),
        generic_params: HashMap::new(),
        trait_methods: HashMap::new(),
        fn_bounds: HashMap::new(),
        active_type_params: Vec::new(),
        active_bounds: Vec::new(),
        resolution,
        interner,
        diags,
        current_ret: TypeId(0),
    };
    checker.current_ret = checker.types.unit;
    checker.check(program);
    TypeCheckResult {
        types: checker.types,
        def_types: checker.def_types,
        node_types: checker.node_types,
        struct_fields: checker.struct_fields,
        enum_variants: checker.enum_variants,
        generic_params: checker.generic_params,
    }
}

struct TypeChecker<'a> {
    types: TypeTable,
    def_types: HashMap<DefId, TypeId>,
    node_types: HashMap<NodeId, TypeId>,
    struct_fields: HashMap<DefId, Vec<(Symbol, TypeId)>>,
    enum_variants: HashMap<DefId, Vec<(Symbol, DefId, Vec<TypeId>)>>,
    generic_params: HashMap<DefId, Vec<Symbol>>,
    trait_methods: HashMap<Symbol, Vec<(Symbol, Vec<TypeId>, TypeId)>>,
    fn_bounds: HashMap<DefId, Vec<(Symbol, Symbol)>>,
    active_type_params: Vec<Symbol>,
    active_bounds: Vec<(Symbol, Symbol)>,
    resolution: &'a ResolutionMap,
    interner: &'a StringInterner,
    diags: &'a mut DiagnosticBag,
    current_ret: TypeId,
}

impl<'a> TypeChecker<'a> {
    fn fmt_ty(&self, id: TypeId) -> String {
        self.types.format(id, self.resolution, self.interner)
    }

    fn std_type_to_id(&mut self, st: StdType) -> TypeId {
        match st {
            StdType::Int => self.types.int,
            StdType::Float => self.types.float,
            StdType::Bool => self.types.bool,
            StdType::Char => self.types.char,
            StdType::String => self.types.string,
            StdType::Unit => self.types.unit,
            StdType::Never => self.types.never,
            StdType::ArrayString => self.types.alloc(Type::Array(self.types.string)),
            StdType::OptionInt => {
                let base = self.resolution.option_def.expect("prelude Option");
                self.types.alloc(Type::Applied {
                    base,
                    args: vec![self.types.int],
                })
            }
            StdType::OptionFloat => {
                let base = self.resolution.option_def.expect("prelude Option");
                self.types.alloc(Type::Applied {
                    base,
                    args: vec![self.types.float],
                })
            }
            StdType::OptionString => {
                let base = self.resolution.option_def.expect("prelude Option");
                self.types.alloc(Type::Applied {
                    base,
                    args: vec![self.types.string],
                })
            }
            StdType::ResultInt => {
                let base = self.resolution.result_def.expect("prelude Result");
                self.types.alloc(Type::Applied {
                    base,
                    args: vec![self.types.int, self.types.string],
                })
            }
            StdType::ResultString => {
                let base = self.resolution.result_def.expect("prelude Result");
                self.types.alloc(Type::Applied {
                    base,
                    args: vec![self.types.string, self.types.string],
                })
            }
            StdType::ResultUnit => {
                let base = self.resolution.result_def.expect("prelude Result");
                self.types.alloc(Type::Applied {
                    base,
                    args: vec![self.types.unit, self.types.string],
                })
            }
            StdType::Never => self.types.never,
            StdType::FnVoidToInt => self.types.alloc(Type::Function {
                params: Vec::new(),
                ret: self.types.int,
            }),
        }
    }

    fn resolve_type_expr(&mut self, ty: &TypeExpr) -> TypeId {
        match ty {
            TypeExpr::Unit { .. } => self.types.unit,
            TypeExpr::Ref { mutable, inner, .. } => {
                let ity = self.resolve_type_expr(inner);
                self.types.alloc(Type::Ref {
                    mutable: *mutable,
                    inner: ity,
                })
            }
            TypeExpr::Array { elem, .. } => {
                let ety = self.resolve_type_expr(elem);
                self.types.alloc(Type::Array(ety))
            }
            TypeExpr::Tuple { elems, .. } => {
                let etys: Vec<TypeId> = elems.iter().map(|e| self.resolve_type_expr(e)).collect();
                self.types.alloc(Type::Tuple(etys))
            }
            TypeExpr::Function { params, ret, .. } => {
                let ptys: Vec<TypeId> = params.iter().map(|p| self.resolve_type_expr(p)).collect();
                let rty = self.resolve_type_expr(ret);
                self.types.alloc(Type::Function {
                    params: ptys,
                    ret: rty,
                })
            }
            TypeExpr::Named {
                name,
                type_args,
                span,
            } => {
                if type_args.is_empty() && self.active_type_params.contains(name) {
                    return self.types.alloc(Type::TypeParam(*name));
                }
                match self.interner.resolve(*name) {
                    "Int" => self.types.int,
                    "Float" => self.types.float,
                    "Bool" => self.types.bool,
                    "Char" => self.types.char,
                    "String" => self.types.string,
                    "Unit" => self.types.unit,
                    other => {
                        if let Some(&def_id) = self.resolution.types_by_name.get(name) {
                            if !type_args.is_empty() {
                                let args: Vec<TypeId> = type_args
                                    .iter()
                                    .map(|a| self.resolve_type_expr(a))
                                    .collect();
                                if Some(def_id) == self.resolution.map_def && args.len() == 2 {
                                    return self.types.alloc(Type::Map(args[0], args[1]));
                                }
                                if Some(def_id) == self.resolution.set_def && args.len() == 1 {
                                    return self.types.alloc(Type::Set(args[0]));
                                }
                                return self.types.alloc(Type::Applied { base: def_id, args });
                            }
                            match self.resolution.def(def_id).kind {
                                DefKind::Struct => self.types.alloc(Type::Struct(def_id)),
                                DefKind::Enum => self.types.alloc(Type::Enum(def_id)),
                                _ => self.types.error,
                            }
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0300",
                                format!("unknown type `{}`", other),
                                *span,
                            ));
                            self.types.error
                        }
                    }
                }
            }
        }
    }

    fn unify(&self, a: TypeId, b: TypeId) -> Option<TypeId> {
        if a == self.types.error || b == self.types.error {
            return Some(self.types.error);
        }
        if a == self.types.never {
            return Some(b);
        }
        if b == self.types.never {
            return Some(a);
        }
        if a == b { Some(a) } else { None }
    }

    fn check(&mut self, program: &Program) {
        // Register prelude Option<T> and Result<T, E> with synthetic TypeParam symbols
        if let Some(opt_def) = self.resolution.option_def {
            let t_param = crate::source::Symbol(u32::MAX - 1);
            let t_ty = self.types.alloc(Type::TypeParam(t_param));
            let opt_applied = self.types.alloc(Type::Applied {
                base: opt_def,
                args: vec![t_ty],
            });
            self.generic_params.insert(opt_def, vec![t_param]);
            let mut variants = Vec::new();
            for (v_name, (ed, v_def)) in &self.resolution.prelude_variants {
                if *ed != opt_def {
                    continue;
                }
                if self.interner.resolve(*v_name) == "Some" {
                    let fty = self.types.alloc(Type::Function {
                        params: vec![t_ty],
                        ret: opt_applied,
                    });
                    self.def_types.insert(*v_def, fty);
                    self.generic_params.insert(*v_def, vec![t_param]);
                    variants.push((*v_name, *v_def, vec![t_ty]));
                } else {
                    self.def_types.insert(*v_def, opt_applied);
                    self.generic_params.insert(*v_def, vec![t_param]);
                    variants.push((*v_name, *v_def, Vec::new()));
                }
            }
            self.enum_variants.insert(opt_def, variants);
        }
        if let Some(res_def) = self.resolution.result_def {
            let t_param = crate::source::Symbol(u32::MAX - 2);
            let e_param = crate::source::Symbol(u32::MAX - 3);
            let t_ty = self.types.alloc(Type::TypeParam(t_param));
            let e_ty = self.types.alloc(Type::TypeParam(e_param));
            let res_applied = self.types.alloc(Type::Applied {
                base: res_def,
                args: vec![t_ty, e_ty],
            });
            self.generic_params.insert(res_def, vec![t_param, e_param]);
            let mut variants = Vec::new();
            for (v_name, (ed, v_def)) in &self.resolution.prelude_variants {
                if *ed != res_def {
                    continue;
                }
                if self.interner.resolve(*v_name) == "Ok" {
                    let fty = self.types.alloc(Type::Function {
                        params: vec![t_ty],
                        ret: res_applied,
                    });
                    self.def_types.insert(*v_def, fty);
                    self.generic_params.insert(*v_def, vec![t_param, e_param]);
                    variants.push((*v_name, *v_def, vec![t_ty]));
                } else {
                    let fty = self.types.alloc(Type::Function {
                        params: vec![e_ty],
                        ret: res_applied,
                    });
                    self.def_types.insert(*v_def, fty);
                    self.generic_params.insert(*v_def, vec![t_param, e_param]);
                    variants.push((*v_name, *v_def, vec![e_ty]));
                }
            }
            self.enum_variants.insert(res_def, variants);
        }

        for item in &program.items {
            match item {
                Item::Struct(s) => {
                    if let Some(&def_id) = self.resolution.node_to_def.get(&s.id) {
                        self.generic_params.insert(def_id, s.generic_params.clone());
                        let st_ty = self.types.alloc(Type::Struct(def_id));
                        self.def_types.insert(def_id, st_ty);
                    }
                }
                Item::Enum(e) => {
                    if let Some(&def_id) = self.resolution.node_to_def.get(&e.id) {
                        self.generic_params.insert(def_id, e.generic_params.clone());
                        let en_ty = self.types.alloc(Type::Enum(def_id));
                        self.def_types.insert(def_id, en_ty);
                    }
                }
                _ => {}
            }
        }

        // Pass 1a.5: register std builtin function types
        for def_info in &self.resolution.defs {
            if let DefKind::StdBuiltin { sig } = def_info.kind {
                let params: Vec<TypeId> =
                    sig.params.iter().map(|t| self.std_type_to_id(*t)).collect();
                let ret = self.std_type_to_id(sig.ret);
                let fn_ty = self.types.alloc(Type::Function { params, ret });
                self.def_types.insert(def_info.id, fn_ty);
            }
        }

        // Pass 1b: resolve struct fields, enum variants, functions, and methods
        for item in &program.items {
            match item {
                Item::Struct(s) => {
                    if let Some(&def_id) = self.resolution.node_to_def.get(&s.id) {
                        self.active_type_params = s.generic_params.clone();
                        let mut fields = Vec::new();
                        for f in &s.fields {
                            let fty = self.resolve_type_expr(&f.ty);
                            fields.push((f.name, fty));
                        }
                        self.active_type_params.clear();
                        self.struct_fields.insert(def_id, fields);
                    }
                }
                Item::Enum(e) => {
                    if let Some(&def_id) = self.resolution.node_to_def.get(&e.id) {
                        self.active_type_params = e.generic_params.clone();
                        let enum_ty = if e.generic_params.is_empty() {
                            self.def_types[&def_id]
                        } else {
                            let args: Vec<TypeId> = e
                                .generic_params
                                .iter()
                                .map(|gp| self.types.alloc(Type::TypeParam(*gp)))
                                .collect();
                            self.types.alloc(Type::Applied { base: def_id, args })
                        };
                        let mut variants = Vec::new();
                        for v in &e.variants {
                            let Some(&vdef) = self.resolution.node_to_def.get(&v.id) else {
                                continue;
                            };
                            let mut vtys = Vec::new();
                            for vf in &v.fields {
                                vtys.push(self.resolve_type_expr(&vf.ty));
                            }
                            let v_expr_ty = if vtys.is_empty() {
                                enum_ty
                            } else {
                                self.types.alloc(Type::Function {
                                    params: vtys.clone(),
                                    ret: enum_ty,
                                })
                            };
                            self.def_types.insert(vdef, v_expr_ty);
                            self.generic_params.insert(vdef, e.generic_params.clone());
                            variants.push((v.name, vdef, vtys));
                        }
                        self.active_type_params.clear();
                        self.enum_variants.insert(def_id, variants);
                    }
                }
                Item::Function(func) => {
                    self.register_fn_sig(func, None);
                }
                Item::Trait(t) => {
                    let mut sigs = Vec::new();
                    for m in &t.methods {
                        let mut ptys = Vec::new();
                        for p in &m.params {
                            if p.is_self {
                                ptys.push(self.types.unit);
                            } else if let Some(te) = &p.ty {
                                ptys.push(self.resolve_type_expr(te));
                            } else {
                                ptys.push(self.types.error);
                            }
                        }
                        let rty = m
                            .ret_type
                            .as_ref()
                            .map(|rt| self.resolve_type_expr(rt))
                            .unwrap_or(self.types.unit);
                        sigs.push((m.name, ptys, rty));
                    }
                    self.trait_methods.insert(t.name, sigs);
                }
                Item::Impl(imp) => {
                    if let Some(&target_def) = self.resolution.node_to_def.get(&imp.id) {
                        self.active_type_params.extend(&imp.generic_params);
                        let self_ty = if !imp.generic_params.is_empty() {
                            let args: Vec<TypeId> = imp
                                .generic_params
                                .iter()
                                .map(|g| self.types.alloc(Type::TypeParam(*g)))
                                .collect();
                            Some(self.types.alloc(Type::Applied {
                                base: target_def,
                                args,
                            }))
                        } else {
                            self.def_types.get(&target_def).copied()
                        };
                        for method in &imp.methods {
                            self.register_fn_sig(method, self_ty);
                        }
                        if let Some(tn) = imp.trait_name {
                            for tr_item in &program.items {
                                if let Item::Trait(tr) = tr_item
                                    && tr.name == tn
                                {
                                    for req in &tr.methods {
                                        if !imp.methods.iter().any(|m| m.name == req.name) {
                                            let m_str = self.interner.resolve(req.name);
                                            let t_str = self.interner.resolve(tn);
                                            self.diags.push(Diagnostic::error(
                                                "E0308",
                                                format!(
                                                    "missing method `{}` in impl of trait `{}`",
                                                    m_str, t_str
                                                ),
                                                imp.span,
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                        self.active_type_params.clear();
                    }
                }
                Item::Import(imp) => {
                    for sub in &imp.items {
                        if let Item::Function(f) = sub {
                            self.register_fn_sig(f, None);
                        }
                    }
                }
            }
        }

        // Pass 2: check function and method bodies
        for item in &program.items {
            match item {
                Item::Function(func) => self.check_fn_body(func),
                Item::Trait(t) => {
                    let mut sigs = Vec::new();
                    for m in &t.methods {
                        let mut ptys = Vec::new();
                        for p in &m.params {
                            if p.is_self {
                                ptys.push(self.types.unit);
                            } else if let Some(te) = &p.ty {
                                ptys.push(self.resolve_type_expr(te));
                            } else {
                                ptys.push(self.types.error);
                            }
                        }
                        let rty = m
                            .ret_type
                            .as_ref()
                            .map(|rt| self.resolve_type_expr(rt))
                            .unwrap_or(self.types.unit);
                        sigs.push((m.name, ptys, rty));
                    }
                    self.trait_methods.insert(t.name, sigs);
                }
                Item::Impl(imp) => {
                    self.active_type_params.extend(&imp.generic_params);
                    for method in &imp.methods {
                        self.check_fn_body(method);
                    }
                    self.active_type_params.clear();
                }
                Item::Struct(_) | Item::Enum(_) => {}
                Item::Import(imp) => {
                    for sub in &imp.items {
                        if let Item::Function(f) = sub {
                            self.check_fn_body(f);
                        }
                    }
                }
            }
        }
    }

    fn register_fn_sig(&mut self, func: &FnDecl, self_ty: Option<TypeId>) {
        let Some(&fn_def) = self.resolution.node_to_def.get(&func.id) else {
            return;
        };
        let prev_active = self.active_type_params.clone();
        self.active_type_params.extend(&func.generic_params);
        self.generic_params
            .insert(fn_def, func.generic_params.clone());
        if !func.generic_bounds.is_empty() {
            self.fn_bounds.insert(fn_def, func.generic_bounds.clone());
        }
        let mut param_tys = Vec::with_capacity(func.params.len());
        for param in &func.params {
            let pty = if param.is_self {
                self_ty.unwrap_or(self.types.error)
            } else if let Some(ty_expr) = &param.ty {
                self.resolve_type_expr(ty_expr)
            } else {
                self.types.error
            };
            if let Some(&pdef) = self.resolution.node_to_def.get(&param.id) {
                self.def_types.insert(pdef, pty);
            }
            param_tys.push(pty);
        }
        let ret_ty = match &func.return_type {
            Some(rt) => self.resolve_type_expr(rt),
            None => self.types.unit,
        };
        self.active_type_params = prev_active;
        let fn_ty = self.types.alloc(Type::Function {
            params: param_tys,
            ret: ret_ty,
        });
        self.def_types.insert(fn_def, fn_ty);
    }

    fn check_fn_body(&mut self, func: &FnDecl) {
        let Some(&fn_def) = self.resolution.node_to_def.get(&func.id) else {
            return;
        };
        let prev_active = self.active_type_params.clone();
        let prev_bounds = self.active_bounds.clone();
        self.active_type_params.extend(&func.generic_params);
        self.active_bounds.extend(&func.generic_bounds);
        let ret_ty = match self
            .def_types
            .get(&fn_def)
            .map(|id| self.types.get(*id).clone())
        {
            Some(Type::Function { ret, .. }) => ret,
            _ => self.types.unit,
        };
        let prev_ret = self.current_ret;
        self.current_ret = ret_ty;
        let body_ty = self.check_block_with_hint(&func.body, Some(ret_ty));
        self.active_type_params = prev_active;
        self.active_bounds = prev_bounds;
        self.current_ret = prev_ret;
        if self.unify(ret_ty, body_ty).is_none() {
            let expected = self.fmt_ty(ret_ty);
            let found = self.fmt_ty(body_ty);
            let err_span = func
                .body
                .tail
                .as_ref()
                .map(|t| t.span)
                .unwrap_or(func.body.span);
            self.diags.push(Diagnostic::error(
                "E0308",
                format!(
                    "mismatched return type: expected `{}`, found `{}`",
                    expected, found
                ),
                err_span,
            ));
        }
    }

    fn check_block(&mut self, block: &Block) -> TypeId {
        self.check_block_with_hint(block, None)
    }

    fn check_block_with_hint(&mut self, block: &Block, hint: Option<TypeId>) -> TypeId {
        let mut diverged = false;
        for stmt in &block.stmts {
            let sty = self.check_stmt(stmt);
            if sty == self.types.never {
                diverged = true;
            }
        }
        let res = if let Some(tail) = &block.tail {
            let tty = self.check_expr_with_hint(tail, hint);
            if diverged { self.types.never } else { tty }
        } else if diverged {
            self.types.never
        } else {
            self.types.unit
        };
        self.node_types.insert(block.id, res);
        res
    }

    fn check_stmt(&mut self, stmt: &Stmt) -> TypeId {
        match stmt {
            Stmt::VarDecl { id, ty, init, .. } => {
                let ann_ty_opt = ty.as_ref().map(|ann| self.resolve_type_expr(ann));
                let init_ty = self.check_expr_with_hint(init, ann_ty_opt);
                let final_ty = if let Some(ann_ty) = ann_ty_opt {
                    if self.unify(ann_ty, init_ty).is_none() {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!(
                                "mismatched types: expected `{}`, found `{}`",
                                self.fmt_ty(ann_ty),
                                self.fmt_ty(init_ty)
                            ),
                            init.span,
                        ));
                        self.types.error
                    } else {
                        ann_ty
                    }
                } else if init_ty == self.types.never {
                    self.types.error
                } else {
                    init_ty
                };
                if let Some(&def_id) = self.resolution.node_to_def.get(id) {
                    self.def_types.insert(def_id, final_ty);
                }
                self.types.unit
            }
            Stmt::TupleDecl {
                bindings,
                init,
                span,
                ..
            } => {
                let init_ty = self.check_expr(init);
                if let Type::Tuple(elems) = self.types.get(init_ty).clone() {
                    if bindings.len() != elems.len() {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!(
                                "tuple destructuring expected {} element(s), found {}",
                                bindings.len(),
                                elems.len()
                            ),
                            *span,
                        ));
                        for b in bindings {
                            if let Some(&def_id) = self.resolution.node_to_def.get(&b.id) {
                                self.def_types.insert(def_id, self.types.error);
                            }
                        }
                    } else {
                        for (b, ety) in bindings.iter().zip(elems.iter()) {
                            if let Some(&def_id) = self.resolution.node_to_def.get(&b.id) {
                                self.def_types.insert(def_id, *ety);
                            }
                        }
                    }
                } else {
                    if init_ty != self.types.error && init_ty != self.types.never {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!(
                                "cannot destructure non-tuple type `{}`",
                                self.fmt_ty(init_ty)
                            ),
                            init.span,
                        ));
                    }
                    for b in bindings {
                        if let Some(&def_id) = self.resolution.node_to_def.get(&b.id) {
                            self.def_types.insert(def_id, self.types.error);
                        }
                    }
                }
                self.types.unit
            }
            Stmt::Return { value, span, .. } => {
                let ret_ty = self.current_ret;
                let val_ty = match value {
                    Some(e) => self.check_expr_with_hint(e, Some(ret_ty)),
                    None => self.types.unit,
                };
                if self.unify(self.current_ret, val_ty).is_none() {
                    let err_span = value.as_ref().map(|e| e.span).unwrap_or(*span);
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        format!(
                            "mismatched return type: expected `{}`, found `{}`",
                            self.fmt_ty(self.current_ret),
                            self.fmt_ty(val_ty)
                        ),
                        err_span,
                    ));
                }
                self.types.never
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => self.types.never,
            Stmt::While { cond, body, .. } => {
                let cond_ty = self.check_expr(cond);
                if cond_ty != self.types.bool && cond_ty != self.types.error {
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        format!(
                            "`while` condition must be `Bool`, found `{}`",
                            self.fmt_ty(cond_ty)
                        ),
                        cond.span,
                    ));
                }
                self.check_block(body);
                self.types.unit
            }
            Stmt::Loop { body, .. } => {
                self.check_block(body);
                self.types.unit
            }
            Stmt::For {
                var_id, iter, body, ..
            } => {
                let iter_ty = self.check_expr(iter);
                let elem_ty = match self.types.get(iter_ty).clone() {
                    Type::Range => self.types.int,
                    Type::Array(e) => e,
                    Type::Error => self.types.error,
                    _ => {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!("cannot iterate over type `{}`", self.fmt_ty(iter_ty)),
                            iter.span,
                        ));
                        self.types.error
                    }
                };
                if let Some(&def_id) = self.resolution.node_to_def.get(var_id) {
                    self.def_types.insert(def_id, elem_ty);
                }
                self.check_block(body);
                self.types.unit
            }
            Stmt::Expr { expr, .. } => self.check_expr(expr),
            Stmt::FnDecl { decl, .. } => {
                self.register_fn_sig(decl, None);
                self.check_fn_body(decl);
                self.types.unit
            }
        }
    }

    fn check_expr(&mut self, expr: &Expr) -> TypeId {
        self.check_expr_with_hint(expr, None)
    }

    fn check_expr_with_hint(&mut self, expr: &Expr, hint: Option<TypeId>) -> TypeId {
        let ty = match &expr.kind {
            ExprKind::Literal(lit) => match lit {
                Literal::Int(_) => self.types.int,
                Literal::Float(_) => self.types.float,
                Literal::Bool(_) => self.types.bool,
                Literal::Char(_) => self.types.char,
                Literal::String(_) => self.types.string,
                Literal::Unit => self.types.unit,
            },
            ExprKind::Var(_) => {
                if let Some(&def_id) = self.resolution.node_to_def.get(&expr.id) {
                    let raw = self
                        .def_types
                        .get(&def_id)
                        .copied()
                        .unwrap_or(self.types.error);
                    // Instantiate generic unit variant (e.g. `None`) from hint if available
                    if let Some(h) = hint
                        && let Some(gparams) = self.generic_params.get(&def_id).cloned()
                        && !gparams.is_empty()
                    {
                        let mut subst = HashMap::new();
                        self.infer_subst(raw, h, &mut subst);
                        self.substitute(raw, &subst)
                    } else {
                        raw
                    }
                } else {
                    self.types.error
                }
            }
            ExprKind::StringInterp(parts) => {
                for part in parts {
                    if let InterpPart::Expr(e) = part {
                        let ety = self.check_expr(e);
                        if !matches!(
                            self.types.get(ety),
                            Type::Int
                                | Type::Float
                                | Type::Bool
                                | Type::Char
                                | Type::String
                                | Type::Unit
                                | Type::Error
                        ) {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("cannot interpolate value of type `{}`", self.fmt_ty(ety)),
                                e.span,
                            ));
                        }
                    }
                }
                self.types.string
            }
            ExprKind::Unary { op, expr: inner } => {
                let ity = self.check_expr(inner);
                if ity == self.types.error {
                    self.types.error
                } else {
                    match op {
                        UnaryOp::Neg => {
                            if ity == self.types.int || ity == self.types.float {
                                ity
                            } else {
                                self.diags.push(Diagnostic::error(
                                    "E0308",
                                    format!(
                                        "cannot apply unary `-` to type `{}`",
                                        self.fmt_ty(ity)
                                    ),
                                    expr.span,
                                ));
                                self.types.error
                            }
                        }
                        UnaryOp::Not => {
                            if ity == self.types.bool {
                                self.types.bool
                            } else {
                                self.diags.push(Diagnostic::error(
                                    "E0308",
                                    format!("cannot apply `!` to type `{}`", self.fmt_ty(ity)),
                                    expr.span,
                                ));
                                self.types.error
                            }
                        }
                        UnaryOp::Ref => {
                            if ity == self.types.error {
                                self.types.error
                            } else if self.root_var_def(inner).is_none() {
                                self.diags.push(Diagnostic::error(
                                    "E0309",
                                    "cannot take reference of a temporary expression",
                                    expr.span,
                                ));
                                self.types.error
                            } else {
                                self.types.alloc(Type::Ref {
                                    mutable: false,
                                    inner: ity,
                                })
                            }
                        }
                        UnaryOp::RefMut => {
                            if ity == self.types.error {
                                self.types.error
                            } else {
                                let can_mut = match &inner.kind {
                                    ExprKind::Unary {
                                        op: UnaryOp::Deref,
                                        expr: p,
                                    } => {
                                        matches!(
                                            self.node_types.get(&p.id).map(|t| self.types.get(*t)),
                                            Some(Type::Ref { mutable: true, .. })
                                        )
                                    }
                                    _ => self.root_var_def(inner).is_some_and(|did| {
                                        matches!(
                                            self.resolution.def(did).kind,
                                            DefKind::Local { mutable: true }
                                                | DefKind::Param {
                                                    mode: ParamMode::Mut
                                                }
                                        )
                                    }),
                                };
                                if !can_mut {
                                    self.diags.push(Diagnostic::error(
                                        "E0384",
                                        "cannot borrow immutable value as mutable",
                                        expr.span,
                                    ));
                                    self.types.error
                                } else {
                                    self.types.alloc(Type::Ref {
                                        mutable: true,
                                        inner: ity,
                                    })
                                }
                            }
                        }
                        UnaryOp::Deref => {
                            if ity == self.types.error {
                                self.types.error
                            } else if let Type::Ref {
                                inner: target_ty, ..
                            } = self.types.get(ity).clone()
                            {
                                target_ty
                            } else {
                                self.diags.push(Diagnostic::error(
                                    "E0308",
                                    format!("cannot dereference type `{}`", self.fmt_ty(ity)),
                                    expr.span,
                                ));
                                self.types.error
                            }
                        }
                    }
                }
            }
            ExprKind::Cast { expr: inner, ty } => {
                let src_ty = self.check_expr(inner);
                let dst_ty = self.resolve_type_expr(ty);
                if src_ty == self.types.error || dst_ty == self.types.error {
                    return self.types.error;
                }
                let ok = src_ty == dst_ty
                    || matches!(
                        (self.types.get(src_ty), self.types.get(dst_ty)),
                        (Type::Int, Type::Float)
                            | (Type::Float, Type::Int)
                            | (Type::Int, Type::Char)
                            | (Type::Char, Type::Int)
                            | (Type::Bool, Type::Int)
                    );
                if !ok {
                    let mut diag = Diagnostic::error(
                        "E0308",
                        format!(
                            "cannot cast `{}` as `{}`",
                            self.fmt_ty(src_ty),
                            self.fmt_ty(dst_ty)
                        ),
                        expr.span,
                    );
                    if src_ty == self.types.string && dst_ty == self.types.int {
                        diag = diag
                            .with_help("use `.parse_int()` to parse a String into `Option<Int>`");
                    } else if src_ty == self.types.string && dst_ty == self.types.float {
                        diag = diag.with_help(
                            "use `.parse_float()` to parse a String into `Option<Float>`",
                        );
                    }
                    self.diags.push(diag);
                    return self.types.error;
                }
                dst_ty
            }
            ExprKind::Try(inner) => self.check_try(inner, expr.span),
            ExprKind::Binary { op, lhs, rhs } => self.check_binary(*op, lhs, rhs, expr.span),
            ExprKind::Assign { op, target, value } => {
                self.check_assign(*op, target, value, expr.span)
            }
            ExprKind::Call { callee, args } => self.check_call(callee, args, hint, expr.span),
            ExprKind::Pipe { lhs, rhs } => self.check_pipe(lhs, rhs, expr.span),
            ExprKind::Closure { params, body } => self.check_closure(params, body, hint, expr.span),
            ExprKind::FieldAccess {
                object,
                field,
                field_span,
            } => self.check_field_access(object, *field, *field_span),
            ExprKind::Index { target, index } => {
                let tty = self.check_expr(target);
                let ity = self.check_expr(index);
                if ity != self.types.int && ity != self.types.error {
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        format!("array index must be `Int`, found `{}`", self.fmt_ty(ity)),
                        index.span,
                    ));
                }
                match self.types.get(tty).clone() {
                    Type::Array(elem) => elem,
                    Type::Error => self.types.error,
                    _ => {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!("cannot index into type `{}`", self.fmt_ty(tty)),
                            target.span,
                        ));
                        self.types.error
                    }
                }
            }
            ExprKind::TupleIndex {
                target,
                index,
                index_span,
            } => {
                let tty = self.check_expr(target);
                match self.types.get(tty).clone() {
                    Type::Tuple(elems) => {
                        if *index < elems.len() {
                            elems[*index]
                        } else {
                            self.diags.push(Diagnostic::error(
                                "E0301",
                                format!(
                                    "tuple index {} out of bounds for tuple of length {}",
                                    index,
                                    elems.len()
                                ),
                                *index_span,
                            ));
                            self.types.error
                        }
                    }
                    Type::Error => self.types.error,
                    _ => {
                        self.diags.push(Diagnostic::error(
                            "E0301",
                            format!("cannot tuple-index into type `{}`", self.fmt_ty(tty)),
                            *index_span,
                        ));
                        self.types.error
                    }
                }
            }
            ExprKind::ArrayLit(elems) => {
                if elems.is_empty() {
                    if let Some(h) = hint
                        && let Type::Array(elem) = self.types.get(h).clone()
                    {
                        self.types.alloc(Type::Array(elem))
                    } else {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            "cannot infer element type of empty array `[]`",
                            expr.span,
                        ));
                        self.types.error
                    }
                } else {
                    let first_ty = self.check_expr(&elems[0]);
                    for e in &elems[1..] {
                        let ety = self.check_expr(e);
                        if self.unify(first_ty, ety).is_none() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!(
                                    "mismatched array element type: expected `{}`, found `{}`",
                                    self.fmt_ty(first_ty),
                                    self.fmt_ty(ety)
                                ),
                                e.span,
                            ));
                        }
                    }
                    self.types.alloc(Type::Array(first_ty))
                }
            }
            ExprKind::TupleLit(elems) => {
                let etys: Vec<TypeId> = elems.iter().map(|e| self.check_expr(e)).collect();
                self.types.alloc(Type::Tuple(etys))
            }
            ExprKind::MapLit(pairs) => {
                if pairs.is_empty() {
                    if let Some(h) = hint
                        && let Type::Map(k, v) = self.types.get(h).clone()
                    {
                        self.types.alloc(Type::Map(k, v))
                    } else {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            "cannot infer key/value types of empty map `{:}`",
                            expr.span,
                        ));
                        self.types.error
                    }
                } else {
                    let k_ty = self.check_expr(&pairs[0].0);
                    let v_ty = self.check_expr(&pairs[0].1);
                    for (k, v) in &pairs[1..] {
                        let kt = self.check_expr(k);
                        let vt = self.check_expr(v);
                        if self.unify(k_ty, kt).is_none() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!(
                                    "mismatched map key type: expected `{}`, found `{}`",
                                    self.fmt_ty(k_ty),
                                    self.fmt_ty(kt)
                                ),
                                k.span,
                            ));
                        }
                        if self.unify(v_ty, vt).is_none() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!(
                                    "mismatched map value type: expected `{}`, found `{}`",
                                    self.fmt_ty(v_ty),
                                    self.fmt_ty(vt)
                                ),
                                v.span,
                            ));
                        }
                    }
                    self.types.alloc(Type::Map(k_ty, v_ty))
                }
            }
            ExprKind::SetLit(elems) => {
                if elems.is_empty() {
                    if let Some(h) = hint
                        && let Type::Set(t) = self.types.get(h).clone()
                    {
                        self.types.alloc(Type::Set(t))
                    } else {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            "cannot infer element type of empty set `#{}`",
                            expr.span,
                        ));
                        self.types.error
                    }
                } else {
                    let first_ty = self.check_expr(&elems[0]);
                    for e in &elems[1..] {
                        let ety = self.check_expr(e);
                        if self.unify(first_ty, ety).is_none() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!(
                                    "mismatched set element type: expected `{}`, found `{}`",
                                    self.fmt_ty(first_ty),
                                    self.fmt_ty(ety)
                                ),
                                e.span,
                            ));
                        }
                    }
                    self.types.alloc(Type::Set(first_ty))
                }
            }
            ExprKind::StructLit {
                name,
                name_span,
                type_args: _,
                fields,
            } => self.check_struct_lit(expr.id, *name, *name_span, fields, expr.span),
            ExprKind::Match { scrutinee, arms } => self.check_match(scrutinee, arms, expr.span),
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let cond_ty = self.check_expr(cond);
                if cond_ty != self.types.bool && cond_ty != self.types.error {
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        format!(
                            "`if` condition must be `Bool`, found `{}`",
                            self.fmt_ty(cond_ty)
                        ),
                        cond.span,
                    ));
                }
                let then_ty = self.check_block_with_hint(then_block, hint);
                let else_hint = hint.or(Some(then_ty));
                match else_branch {
                    Some(ElseBranch::Block(eb)) => {
                        let else_ty = self.check_block_with_hint(eb, else_hint);
                        match self.unify(then_ty, else_ty) {
                            Some(t) => t,
                            None => {
                                self.diags.push(Diagnostic::error(
                                    "E0308",
                                    format!(
                                        "`if` and `else` have incompatible types: `{}` vs `{}`",
                                        self.fmt_ty(then_ty),
                                        self.fmt_ty(else_ty)
                                    ),
                                    expr.span,
                                ));
                                self.types.error
                            }
                        }
                    }
                    Some(ElseBranch::If(eif)) => {
                        let else_ty = self.check_expr_with_hint(eif, else_hint);
                        match self.unify(then_ty, else_ty) {
                            Some(t) => t,
                            None => {
                                self.diags.push(Diagnostic::error(
                                    "E0308",
                                    format!(
                                        "`if` and `else if` have incompatible types: `{}` vs `{}`",
                                        self.fmt_ty(then_ty),
                                        self.fmt_ty(else_ty)
                                    ),
                                    expr.span,
                                ));
                                self.types.error
                            }
                        }
                    }
                    None => {
                        if then_ty != self.types.unit
                            && then_ty != self.types.never
                            && then_ty != self.types.error
                        {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!(
                                    "`if` without `else` must evaluate to `Unit`, found `{}`",
                                    self.fmt_ty(then_ty)
                                ),
                                expr.span,
                            ));
                        }
                        self.types.unit
                    }
                }
            }
            ExprKind::IfLet {
                pattern,
                expr: scrut,
                then_block,
                else_branch,
            } => {
                let scr_ty = self.check_expr(scrut);
                self.check_pattern(pattern, scr_ty);
                let then_ty = self.check_block(then_block);
                match else_branch {
                    Some(eb) => {
                        let else_ty = match eb {
                            ElseBranch::Block(b) => self.check_block(b),
                            ElseBranch::If(e) => self.check_expr(e),
                        };
                        match self.unify(then_ty, else_ty) {
                            Some(t) => t,
                            None => {
                                self.diags.push(Diagnostic::error(
                                    "E0308",
                                    format!(
                                        "`if let` and `else` have incompatible types: `{}` vs `{}`",
                                        self.fmt_ty(then_ty),
                                        self.fmt_ty(else_ty)
                                    ),
                                    expr.span,
                                ));
                                self.types.error
                            }
                        }
                    }
                    None => {
                        if then_ty != self.types.unit
                            && then_ty != self.types.never
                            && then_ty != self.types.error
                        {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!(
                                    "`if let` without `else` must evaluate to `Unit`, found `{}`",
                                    self.fmt_ty(then_ty)
                                ),
                                expr.span,
                            ));
                        }
                        self.types.unit
                    }
                }
            }
            ExprKind::Block(b) | ExprKind::Unsafe(b) => self.check_block_with_hint(b, hint),
            ExprKind::Async(b) => {
                let inner = self.check_block(b);
                self.types.alloc(Type::Future(inner))
            }
            ExprKind::Await(inner) => {
                let fty = self.check_expr(inner);
                if fty == self.types.error {
                    self.types.error
                } else if let Type::Future(out_ty) = self.types.get(fty).clone() {
                    out_ty
                } else {
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        format!("`await` requires a `Future`, found `{}`", self.fmt_ty(fty)),
                        expr.span,
                    ));
                    self.types.error
                }
            }
        };
        self.node_types.insert(expr.id, ty);
        ty
    }

    fn check_field_access(&mut self, object: &Expr, field: Symbol, field_span: Span) -> TypeId {
        // Check if `object` is a Module (`math.square`) or Enum (`Status.Pending`)
        if let ExprKind::Var(_) = object.kind
            && let Some(&def_id) = self.resolution.node_to_def.get(&object.id)
        {
            if self.resolution.def(def_id).kind == DefKind::Module {
                if let Some(&(item_def, is_pub)) =
                    self.resolution.module_exports.get(&(def_id, field))
                {
                    if !is_pub {
                        let f_str = self.interner.resolve(field);
                        self.diags.push(Diagnostic::error(
                            "E0203",
                            format!("function `{}` is private", f_str),
                            field_span,
                        ));
                        return self.types.error;
                    }
                    return self
                        .def_types
                        .get(&item_def)
                        .copied()
                        .unwrap_or(self.types.error);
                } else {
                    let m_str = self.interner.resolve(self.resolution.def(def_id).name);
                    let f_str = self.interner.resolve(field);
                    self.diags.push(Diagnostic::error(
                        "E0301",
                        format!("no item `{}` in module `{}`", f_str, m_str),
                        field_span,
                    ));
                    return self.types.error;
                }
            }
            if self.resolution.def(def_id).kind == DefKind::Enum {
                self.node_types.insert(object.id, self.def_types[&def_id]);
                if let Some(&vdef) = self.resolution.enum_variants.get(&(def_id, field)) {
                    return self.def_types[&vdef];
                } else {
                    let e_str = self.interner.resolve(self.resolution.def(def_id).name);
                    let f_str = self.interner.resolve(field);
                    self.diags.push(Diagnostic::error(
                        "E0301",
                        format!("no variant `{}` on enum `{}`", f_str, e_str),
                        field_span,
                    ));
                    return self.types.error;
                }
            }
        }

        let mut obj_ty = self.check_expr(object);
        while let Type::Ref { inner, .. } = self.types.get(obj_ty).clone() {
            obj_ty = inner;
        }
        if obj_ty == self.types.error {
            return self.types.error;
        }
        match self.types.get(obj_ty).clone() {
            Type::Struct(def_id) => {
                if let Some(fields) = self.struct_fields.get(&def_id)
                    && let Some((_, fty)) = fields.iter().find(|(n, _)| *n == field)
                {
                    return *fty;
                }
            }
            Type::Applied { base, args } => {
                if let Some(fields) = self.struct_fields.get(&base)
                    && let Some((_, fty)) = fields.iter().find(|(n, _)| *n == field)
                {
                    let fty = *fty;
                    let mut subst = HashMap::new();
                    if let Some(gps) = self.generic_params.get(&base) {
                        for (gp, arg) in gps.iter().zip(args.iter()) {
                            subst.insert(*gp, *arg);
                        }
                    }
                    return self.substitute(fty, &subst);
                }
            }
            _ => {}
        }
        let f_str = self.interner.resolve(field);
        self.diags.push(Diagnostic::error(
            "E0301",
            format!("no field `{}` on type `{}`", f_str, self.fmt_ty(obj_ty)),
            field_span,
        ));
        self.types.error
    }

    fn check_struct_lit(
        &mut self,
        expr_id: NodeId,
        name: Symbol,
        name_span: Span,
        fields: &[FieldInit],
        span: Span,
    ) -> TypeId {
        let Some(&def_id) = self.resolution.node_to_def.get(&expr_id) else {
            for f in fields {
                self.check_expr(&f.value);
            }
            return self.types.error;
        };
        if self.resolution.def(def_id).kind != DefKind::Struct {
            let n_str = self.interner.resolve(name);
            self.diags.push(Diagnostic::error(
                "E0308",
                format!("`{}` is not a struct", n_str),
                name_span,
            ));
            return self.types.error;
        }
        let expected_fields = self.struct_fields.get(&def_id).cloned().unwrap_or_default();
        let gps = self
            .generic_params
            .get(&def_id)
            .cloned()
            .unwrap_or_default();
        let mut subst = HashMap::new();
        let mut seen = HashSet::new();
        let mut field_vals = Vec::new();
        for f in fields {
            let val_ty = self.check_expr(&f.value);
            if !seen.insert(f.name) {
                let fnm = self.interner.resolve(f.name);
                self.diags.push(Diagnostic::error(
                    "E0302",
                    format!("duplicate field `{}` in struct literal", fnm),
                    f.name_span,
                ));
                continue;
            }
            if let Some((_, exp_ty)) = expected_fields.iter().find(|(n, _)| *n == f.name) {
                if !gps.is_empty() {
                    self.infer_subst(*exp_ty, val_ty, &mut subst);
                }
                field_vals.push((f.name, *exp_ty, val_ty, f.value.span));
            } else {
                let fnm = self.interner.resolve(f.name);
                let snm = self.interner.resolve(name);
                self.diags.push(Diagnostic::error(
                    "E0301",
                    format!("struct `{}` has no field `{}`", snm, fnm),
                    f.name_span,
                ));
            }
        }
        for (_, exp_ty, val_ty, vspan) in field_vals {
            let concrete_exp = self.substitute(exp_ty, &subst);
            if self.unify(concrete_exp, val_ty).is_none() {
                self.diags.push(Diagnostic::error(
                    "E0308",
                    format!(
                        "mismatched field type: expected `{}`, found `{}`",
                        self.fmt_ty(concrete_exp),
                        self.fmt_ty(val_ty)
                    ),
                    vspan,
                ));
            }
        }
        for (exp_name, _) in &expected_fields {
            if !seen.contains(exp_name) {
                let fnm = self.interner.resolve(*exp_name);
                let snm = self.interner.resolve(name);
                self.diags.push(Diagnostic::error(
                    "E0303",
                    format!("missing field `{}` in initializer of `{}`", fnm, snm),
                    span,
                ));
            }
        }
        if !gps.is_empty() {
            let args: Vec<TypeId> = gps
                .iter()
                .map(|g| subst.get(g).copied().unwrap_or(self.types.error))
                .collect();
            self.types.alloc(Type::Applied { base: def_id, args })
        } else {
            self.def_types[&def_id]
        }
    }

    fn check_match(&mut self, scrutinee: &Expr, arms: &[MatchArm], span: Span) -> TypeId {
        let scr_ty = self.check_expr(scrutinee);
        if arms.is_empty() {
            self.diags.push(Diagnostic::error(
                "E0310",
                "`match` expression must have at least one arm",
                span,
            ));
            return self.types.error;
        }

        let mut has_wildcard = false;
        let mut covered_variants: HashSet<Symbol> = HashSet::new();
        let mut covered_bools: HashSet<bool> = HashSet::new();
        let mut result_ty: Option<TypeId> = None;

        for arm in arms {
            let (is_wild, var_sym, bool_val) = self.check_pattern(&arm.pattern, scr_ty);
            if is_wild {
                has_wildcard = true;
            }
            if let Some(vs) = var_sym {
                covered_variants.insert(vs);
            }
            if let Some(bv) = bool_val {
                covered_bools.insert(bv);
            }
            let body_ty = self.check_expr(&arm.body);
            if let Some(prev) = result_ty {
                match self.unify(prev, body_ty) {
                    Some(unified) => result_ty = Some(unified),
                    None => {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!(
                                "`match` arms have incompatible types: expected `{}`, found `{}`",
                                self.fmt_ty(prev),
                                self.fmt_ty(body_ty)
                            ),
                            arm.body.span,
                        ));
                        result_ty = Some(self.types.error);
                    }
                }
            } else {
                result_ty = Some(body_ty);
            }
        }

        // Exhaustiveness check
        if !has_wildcard && scr_ty != self.types.error {
            match self.types.get(scr_ty).clone() {
                Type::Enum(enum_def) | Type::Applied { base: enum_def, .. } => {
                    if let Some(variants) = self.enum_variants.get(&enum_def) {
                        let missing: Vec<String> = variants
                            .iter()
                            .filter(|(name, _, _)| !covered_variants.contains(name))
                            .map(|(name, _, _)| self.interner.resolve(*name).to_owned())
                            .collect();
                        if !missing.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0310",
                                format!(
                                    "non-exhaustive patterns: `{}` not covered",
                                    missing.join("`, `")
                                ),
                                span,
                            ));
                        }
                    }
                }
                Type::Bool => {
                    if !covered_bools.contains(&true) || !covered_bools.contains(&false) {
                        self.diags.push(Diagnostic::error(
                            "E0310",
                            "non-exhaustive patterns on `Bool`",
                            span,
                        ));
                    }
                }
                _ => {
                    self.diags.push(Diagnostic::error(
                        "E0310",
                        "non-exhaustive patterns: add a wildcard `_` arm",
                        span,
                    ));
                }
            }
        }

        result_ty.unwrap_or(self.types.unit)
    }

    fn check_pattern(
        &mut self,
        pattern: &Pattern,
        expected_ty: TypeId,
    ) -> (bool, Option<Symbol>, Option<bool>) {
        match pattern {
            Pattern::Wildcard(_) => (true, None, None),
            Pattern::Binding { id, name, span } => {
                if let Some(&def_id) = self.resolution.node_to_def.get(id) {
                    if self.resolution.def(def_id).kind == DefKind::EnumVariant {
                        return self.check_variant_pattern(def_id, *name, &[], expected_ty, *span);
                    }
                    self.def_types.insert(def_id, expected_ty);
                }
                (true, None, None)
            }
            Pattern::Constructor {
                id,
                name,
                bindings,
                span,
                ..
            } => {
                let Some(&var_def) = self.resolution.node_to_def.get(id) else {
                    return (false, None, None);
                };
                self.check_variant_pattern(var_def, *name, bindings, expected_ty, *span)
            }
            Pattern::Literal(lit, span) => {
                let (lit_ty, bool_val) = match lit {
                    Literal::Int(_) => (self.types.int, None),
                    Literal::Float(_) => (self.types.float, None),
                    Literal::Bool(b) => (self.types.bool, Some(*b)),
                    Literal::Char(_) => (self.types.char, None),
                    Literal::String(_) => (self.types.string, None),
                    Literal::Unit => (self.types.unit, None),
                };
                if self.unify(expected_ty, lit_ty).is_none() {
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        format!(
                            "mismatched pattern type: expected `{}`, found `{}`",
                            self.fmt_ty(expected_ty),
                            self.fmt_ty(lit_ty)
                        ),
                        *span,
                    ));
                }
                (false, None, bool_val)
            }
            Pattern::EnumVariant {
                id,
                variant,
                bindings,
                span,
                ..
            } => {
                let Some(&var_def) = self.resolution.node_to_def.get(id) else {
                    return (false, None, None);
                };
                self.check_variant_pattern(var_def, *variant, bindings, expected_ty, *span)
            }
        }
    }

    fn check_variant_pattern(
        &mut self,
        var_def: DefId,
        variant: Symbol,
        bindings: &[Pattern],
        expected_ty: TypeId,
        span: Span,
    ) -> (bool, Option<Symbol>, Option<bool>) {
        let (enum_def, subst) = match self.types.get(expected_ty).clone() {
            Type::Enum(ed) => (ed, HashMap::new()),
            Type::Applied { base, args } => {
                let mut s = HashMap::new();
                if let Some(gps) = self.generic_params.get(&base) {
                    for (gp, arg) in gps.iter().zip(args.iter()) {
                        s.insert(*gp, *arg);
                    }
                }
                (base, s)
            }
            _ => {
                if expected_ty != self.types.error {
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        format!(
                            "mismatched pattern: expected `{}`, found enum variant",
                            self.fmt_ty(expected_ty)
                        ),
                        span,
                    ));
                }
                return (false, None, None);
            }
        };
        if let Some(variants) = self.enum_variants.get(&enum_def).cloned() {
            if let Some((_, _, field_tys)) = variants.iter().find(|(_, vd, _)| *vd == var_def) {
                if field_tys.len() != bindings.len() {
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        format!(
                            "variant expects {} field(s), pattern has {}",
                            field_tys.len(),
                            bindings.len()
                        ),
                        span,
                    ));
                } else {
                    for (pat, fty) in bindings.iter().zip(field_tys.iter()) {
                        let sub_fty = self.substitute(*fty, &subst);
                        self.check_pattern(pat, sub_fty);
                    }
                }
            } else {
                self.diags.push(Diagnostic::error(
                    "E0308",
                    format!(
                        "variant does not belong to enum `{}`",
                        self.fmt_ty(expected_ty)
                    ),
                    span,
                ));
            }
        }
        (false, Some(variant), None)
    }

    fn check_binary(&mut self, op: BinaryOp, lhs: &Expr, rhs: &Expr, span: Span) -> TypeId {
        let lty = self.check_expr(lhs);
        let rty = self.check_expr(rhs);
        if lty == self.types.error || rty == self.types.error {
            return self.types.error;
        }
        match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
                if op == BinaryOp::Add && lty == self.types.string && rty == self.types.string {
                    self.types.string
                } else if lty == rty && (lty == self.types.int || lty == self.types.float) {
                    lty
                } else {
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        format!(
                            "cannot apply arithmetic operator to `{}` and `{}`",
                            self.fmt_ty(lty),
                            self.fmt_ty(rty)
                        ),
                        span,
                    ));
                    self.types.error
                }
            }
            BinaryOp::Rem => {
                if lty == self.types.int && rty == self.types.int {
                    self.types.int
                } else {
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        format!(
                            "`%` requires `Int` operands, found `{}` and `{}`",
                            self.fmt_ty(lty),
                            self.fmt_ty(rty)
                        ),
                        span,
                    ));
                    self.types.error
                }
            }
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                if lty == rty && (lty == self.types.int || lty == self.types.float) {
                    self.types.bool
                } else {
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        format!(
                            "cannot compare `{}` and `{}`",
                            self.fmt_ty(lty),
                            self.fmt_ty(rty)
                        ),
                        span,
                    ));
                    self.types.error
                }
            }
            BinaryOp::Eq | BinaryOp::Ne => {
                if lty == rty {
                    self.types.bool
                } else {
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        format!(
                            "cannot compare `{}` and `{}` for equality",
                            self.fmt_ty(lty),
                            self.fmt_ty(rty)
                        ),
                        span,
                    ));
                    self.types.error
                }
            }
            BinaryOp::And | BinaryOp::Or => {
                if lty == self.types.bool && rty == self.types.bool {
                    self.types.bool
                } else {
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        format!(
                            "logical operator requires `Bool` operands, found `{}` and `{}`",
                            self.fmt_ty(lty),
                            self.fmt_ty(rty)
                        ),
                        span,
                    ));
                    self.types.error
                }
            }
            BinaryOp::Range | BinaryOp::RangeInclusive => {
                if lty == self.types.int && rty == self.types.int {
                    self.types.range
                } else {
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        format!(
                            "range bounds must be `Int`, found `{}` and `{}`",
                            self.fmt_ty(lty),
                            self.fmt_ty(rty)
                        ),
                        span,
                    ));
                    self.types.error
                }
            }
        }
    }

    fn root_var_def(&self, expr: &Expr) -> Option<DefId> {
        match &expr.kind {
            ExprKind::Var(_) => self.resolution.node_to_def.get(&expr.id).copied(),
            ExprKind::FieldAccess { object, .. } => self.root_var_def(object),
            ExprKind::Index { target, .. } => self.root_var_def(target),
            _ => None,
        }
    }

    fn check_assign(&mut self, op: AssignOp, target: &Expr, value: &Expr, span: Span) -> TypeId {
        let tty = self.check_expr(target);

        let vty = match op {
            AssignOp::Assign if tty != self.types.error => {
                self.check_expr_with_hint(value, Some(tty))
            }
            _ => self.check_expr(value),
        };

        if let ExprKind::Unary {
            op: UnaryOp::Deref,
            expr: ptr_expr,
        } = &target.kind
        {
            if let Some(&pty) = self.node_types.get(&ptr_expr.id) {
                match self.types.get(pty) {
                    Type::Ref { mutable: true, .. } | Type::Error => {}
                    Type::Ref { mutable: false, .. } => {
                        self.diags.push(Diagnostic::error(
                            "E0384",
                            format!(
                                "cannot assign through immutable reference `{}`",
                                self.fmt_ty(pty)
                            ),
                            target.span,
                        ));
                    }
                    _ => {
                        self.diags.push(Diagnostic::error(
                            "E0309",
                            "invalid assignment target",
                            target.span,
                        ));
                    }
                }
            }
        } else {
            let Some(def_id) = self.root_var_def(target) else {
                self.diags.push(Diagnostic::error(
                    "E0309",
                    "invalid assignment target",
                    target.span,
                ));
                return self.types.unit;
            };

            let def_info = self.resolution.def(def_id);
            match def_info.kind {
                DefKind::Local { mutable: true } => {}
                DefKind::Local { mutable: false } => {
                    let name = self.interner.resolve(def_info.name);
                    self.diags.push(
                        Diagnostic::error(
                            "E0384",
                            format!("cannot assign to immutable variable `{}`", name),
                            target.span,
                        )
                        .with_note(def_info.span, "declared as immutable here")
                        .with_help(format!("consider declaring it as `mut {}`", name)),
                    );
                }
                DefKind::Param {
                    mode: ParamMode::Mut,
                } => {}
                DefKind::Param { .. } => {
                    let name = self.interner.resolve(def_info.name);
                    self.diags.push(Diagnostic::error(
                        "E0384",
                        format!("cannot assign to immutable parameter `{}`", name),
                        target.span,
                    ));
                }
                _ => {
                    self.diags.push(Diagnostic::error(
                        "E0309",
                        "cannot assign to a function or type",
                        target.span,
                    ));
                }
            }
        }

        if tty != self.types.error && vty != self.types.error {
            match op {
                AssignOp::Assign => {
                    if self.unify(tty, vty).is_none() {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!(
                                "mismatched types in assignment: expected `{}`, found `{}`",
                                self.fmt_ty(tty),
                                self.fmt_ty(vty)
                            ),
                            span,
                        ));
                    }
                }
                AssignOp::RemAssign => {
                    if tty != self.types.int || vty != self.types.int {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            "`%=` requires `Int` operands",
                            span,
                        ));
                    }
                }
                AssignOp::AddAssign
                | AssignOp::SubAssign
                | AssignOp::MulAssign
                | AssignOp::DivAssign => {
                    if tty != vty || (tty != self.types.int && tty != self.types.float) {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!(
                                "cannot apply compound assignment to `{}` and `{}`",
                                self.fmt_ty(tty),
                                self.fmt_ty(vty)
                            ),
                            span,
                        ));
                    }
                }
            }
        }
        self.types.unit
    }

    fn check_call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        hint: Option<TypeId>,
        span: Span,
    ) -> TypeId {
        // Handle array iterator methods before eager arg checking so closures receive element type hints.
        if let ExprKind::FieldAccess { object, field, .. } = &callee.kind {
            let method_name = self.interner.resolve(*field);
            if matches!(method_name, "map" | "filter" | "reduce" | "any" | "all") {
                let obj_ty = self.check_expr(object);
                if let Type::Array(elem) = self.types.get(obj_ty).clone() {
                    match method_name {
                        "map" => {
                            if args.len() != 1 {
                                self.diags.push(Diagnostic::error(
                                    "E0308",
                                    format!("`map` expects 1 argument, found {}", args.len()),
                                    span,
                                ));
                                return self.types.error;
                            }
                            let fn_hint = self.types.alloc(Type::Function {
                                params: vec![elem],
                                ret: self.types.error,
                            });
                            let f_ty = self.check_expr_with_hint(&args[0], Some(fn_hint));
                            if let Type::Function { params, ret } = self.types.get(f_ty).clone() {
                                if params.len() != 1 || self.unify(params[0], elem).is_none() {
                                    self.diags.push(Diagnostic::error(
                                        "E0308",
                                        format!("`map` closure must take `{}`", self.fmt_ty(elem)),
                                        args[0].span,
                                    ));
                                    return self.types.error;
                                }
                                return self.types.alloc(Type::Array(ret));
                            }
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                "`map` expects a function argument",
                                args[0].span,
                            ));
                            return self.types.error;
                        }
                        "filter" | "any" | "all" => {
                            if args.len() != 1 {
                                self.diags.push(Diagnostic::error(
                                    "E0308",
                                    format!(
                                        "`{}` expects 1 argument, found {}",
                                        method_name,
                                        args.len()
                                    ),
                                    span,
                                ));
                                return self.types.error;
                            }
                            let fn_hint = self.types.alloc(Type::Function {
                                params: vec![elem],
                                ret: self.types.bool,
                            });
                            let f_ty = self.check_expr_with_hint(&args[0], Some(fn_hint));
                            if let Type::Function { params, ret } = self.types.get(f_ty).clone() {
                                if params.len() != 1
                                    || self.unify(params[0], elem).is_none()
                                    || self.unify(ret, self.types.bool).is_none()
                                {
                                    self.diags.push(Diagnostic::error(
                                        "E0308",
                                        format!(
                                            "`{}` closure must have type `({}) -> Bool`",
                                            method_name,
                                            self.fmt_ty(elem)
                                        ),
                                        args[0].span,
                                    ));
                                    return self.types.error;
                                }
                                return if method_name == "filter" {
                                    obj_ty
                                } else {
                                    self.types.bool
                                };
                            }
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("`{}` expects a predicate function argument", method_name),
                                args[0].span,
                            ));
                            return self.types.error;
                        }
                        "reduce" => {
                            if args.len() != 2 {
                                self.diags.push(Diagnostic::error(
                                    "E0308",
                                    format!("`reduce` expects 2 arguments, found {}", args.len()),
                                    span,
                                ));
                                return self.types.error;
                            }
                            let acc_ty = self.check_expr(&args[0]);
                            let fn_hint = self.types.alloc(Type::Function {
                                params: vec![acc_ty, elem],
                                ret: acc_ty,
                            });
                            let f_ty = self.check_expr_with_hint(&args[1], Some(fn_hint));
                            if let Type::Function { params, ret } = self.types.get(f_ty).clone() {
                                if params.len() != 2
                                    || self.unify(params[0], acc_ty).is_none()
                                    || self.unify(params[1], elem).is_none()
                                    || self.unify(ret, acc_ty).is_none()
                                {
                                    self.diags.push(Diagnostic::error(
                                        "E0308",
                                        format!(
                                            "`reduce` closure must have type `({}, {}) -> {}`",
                                            self.fmt_ty(acc_ty),
                                            self.fmt_ty(elem),
                                            self.fmt_ty(acc_ty)
                                        ),
                                        args[1].span,
                                    ));
                                    return self.types.error;
                                }
                                return acc_ty;
                            }
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                "`reduce` expects a function as its second argument",
                                args[1].span,
                            ));
                            return self.types.error;
                        }
                        _ => {}
                    }
                }
            }
        }

        let arg_tys: Vec<TypeId> = args.iter().map(|a| self.check_expr(a)).collect();

        // Method call: `receiver.method(args...)`
        if let ExprKind::FieldAccess {
            object,
            field,
            field_span,
        } = &callee.kind
        {
            let is_enum_or_mod = if let ExprKind::Var(_) = object.kind {
                self.resolution
                    .node_to_def
                    .get(&object.id)
                    .is_some_and(|d| {
                        matches!(
                            self.resolution.def(*d).kind,
                            DefKind::Enum | DefKind::Module
                        )
                    })
            } else {
                false
            };

            if let ExprKind::Var(_) = object.kind
                && let Some(&obj_def) = self.resolution.node_to_def.get(&object.id)
            {
                let mname = self.interner.resolve(*field);
                if Some(obj_def) == self.resolution.map_def && mname == "new" {
                    if !arg_tys.is_empty() {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!("`Map.new` expects 0 arguments, found {}", arg_tys.len()),
                            span,
                        ));
                    }
                    if let Some(h) = hint
                        && let Type::Map(k, v) = self.types.get(h).clone()
                    {
                        return self.types.alloc(Type::Map(k, v));
                    }
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        "cannot infer types for `Map.new()`; add a type annotation like `m: Map<String, Int> := Map.new()`",
                        span,
                    ));
                    return self.types.error;
                }
                if Some(obj_def) == self.resolution.set_def {
                    if mname == "new" {
                        if !arg_tys.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("`Set.new` expects 0 arguments, found {}", arg_tys.len()),
                                span,
                            ));
                        }
                        if let Some(h) = hint
                            && let Type::Set(t) = self.types.get(h).clone()
                        {
                            return self.types.alloc(Type::Set(t));
                        }
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            "cannot infer element type for `Set.new()`; add a type annotation like `s: Set<Int> := Set.new()`",
                            span,
                        ));
                        return self.types.error;
                    }
                    if mname == "from" {
                        if arg_tys.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("`Set.from` expects 1 argument, found {}", arg_tys.len()),
                                span,
                            ));
                            return self.types.error;
                        }
                        if let Type::Array(elem) = self.types.get(arg_tys[0]).clone() {
                            return self.types.alloc(Type::Set(elem));
                        }
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!(
                                "`Set.from` expects an array `[T]`, found `{}`",
                                self.fmt_ty(arg_tys[0])
                            ),
                            args[0].span,
                        ));
                        return self.types.error;
                    }
                }
            }

            if !is_enum_or_mod {
                let obj_ty = self.check_expr(object);
                if obj_ty == self.types.error {
                    return self.types.error;
                }
                let method_name = self.interner.resolve(*field);
                match (self.types.get(obj_ty).clone(), method_name) {
                    (Type::Array(_), "len")
                    | (Type::String, "len")
                    | (Type::Map(_, _), "len")
                    | (Type::Set(_), "len") => {
                        if !arg_tys.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("`len` expects 0 arguments, found {}", arg_tys.len()),
                                span,
                            ));
                        }
                        return self.types.int;
                    }
                    (Type::Array(_), "is_empty")
                    | (Type::String, "is_empty")
                    | (Type::Map(_, _), "is_empty")
                    | (Type::Set(_), "is_empty") => {
                        if !arg_tys.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("`is_empty` expects 0 arguments, found {}", arg_tys.len()),
                                span,
                            ));
                        }
                        return self.types.bool;
                    }
                    (Type::Array(elem), "pop") => {
                        if !arg_tys.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("`pop` expects 0 arguments, found {}", arg_tys.len()),
                                span,
                            ));
                        }
                        let base = self.resolution.option_def.expect("prelude Option");
                        return self.types.alloc(Type::Applied {
                            base,
                            args: vec![elem],
                        });
                    }
                    (Type::Int, "to_float") => {
                        if !arg_tys.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("`to_float` expects 0 arguments, found {}", arg_tys.len()),
                                span,
                            ));
                        }
                        return self.types.float;
                    }
                    (Type::Float | Type::Bool | Type::Char, "to_int") => {
                        if !arg_tys.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("`to_int` expects 0 arguments, found {}", arg_tys.len()),
                                span,
                            ));
                        }
                        return self.types.int;
                    }
                    (
                        Type::Int | Type::Float | Type::Bool | Type::Char | Type::String,
                        "to_string",
                    ) => {
                        if !arg_tys.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("`to_string` expects 0 arguments, found {}", arg_tys.len()),
                                span,
                            ));
                        }
                        return self.types.string;
                    }
                    (Type::String, "parse_int") => {
                        if !arg_tys.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("`parse_int` expects 0 arguments, found {}", arg_tys.len()),
                                span,
                            ));
                        }
                        let base = self.resolution.option_def.expect("prelude Option");
                        return self.types.alloc(Type::Applied {
                            base,
                            args: vec![self.types.int],
                        });
                    }
                    (Type::String, "parse_float") => {
                        if !arg_tys.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!(
                                    "`parse_float` expects 0 arguments, found {}",
                                    arg_tys.len()
                                ),
                                span,
                            ));
                        }
                        let base = self.resolution.option_def.expect("prelude Option");
                        return self.types.alloc(Type::Applied {
                            base,
                            args: vec![self.types.float],
                        });
                    }
                    (Type::String, "chars") => {
                        if !arg_tys.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("`chars` expects 0 arguments, found {}", arg_tys.len()),
                                span,
                            ));
                        }
                        return self.types.alloc(Type::Array(self.types.char));
                    }
                    (Type::Array(elem), "push") => {
                        if arg_tys.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("`push` expects 1 argument, found {}", arg_tys.len()),
                                span,
                            ));
                        } else if self.unify(elem, arg_tys[0]).is_none() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!(
                                    "mismatched argument type: expected `{}`, found `{}`",
                                    self.fmt_ty(elem),
                                    self.fmt_ty(arg_tys[0])
                                ),
                                args[0].span,
                            ));
                        }
                        return self.types.unit;
                    }
                    (Type::Map(k_ty, v_ty), "set" | "insert") => {
                        if arg_tys.len() != 2 {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!(
                                    "`{}` expects 2 arguments, found {}",
                                    method_name,
                                    arg_tys.len()
                                ),
                                span,
                            ));
                        } else {
                            if self.unify(k_ty, arg_tys[0]).is_none() {
                                self.diags.push(Diagnostic::error(
                                    "E0308",
                                    format!(
                                        "mismatched map key type: expected `{}`, found `{}`",
                                        self.fmt_ty(k_ty),
                                        self.fmt_ty(arg_tys[0])
                                    ),
                                    args[0].span,
                                ));
                            }
                            if self.unify(v_ty, arg_tys[1]).is_none() {
                                self.diags.push(Diagnostic::error(
                                    "E0308",
                                    format!(
                                        "mismatched map value type: expected `{}`, found `{}`",
                                        self.fmt_ty(v_ty),
                                        self.fmt_ty(arg_tys[1])
                                    ),
                                    args[1].span,
                                ));
                            }
                        }
                        return self.types.unit;
                    }
                    (Type::Map(k_ty, v_ty), "get") => {
                        if arg_tys.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("`get` expects 1 argument, found {}", arg_tys.len()),
                                span,
                            ));
                        } else if self.unify(k_ty, arg_tys[0]).is_none() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!(
                                    "mismatched map key type: expected `{}`, found `{}`",
                                    self.fmt_ty(k_ty),
                                    self.fmt_ty(arg_tys[0])
                                ),
                                args[0].span,
                            ));
                        }
                        if let Some(opt_def) = self.resolution.option_def {
                            return self.types.alloc(Type::Applied {
                                base: opt_def,
                                args: vec![v_ty],
                            });
                        }
                        return self.types.error;
                    }
                    (Type::Map(k_ty, _), "has" | "contains" | "remove") => {
                        if arg_tys.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!(
                                    "`{}` expects 1 argument, found {}",
                                    method_name,
                                    arg_tys.len()
                                ),
                                span,
                            ));
                        } else if self.unify(k_ty, arg_tys[0]).is_none() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!(
                                    "mismatched map key type: expected `{}`, found `{}`",
                                    self.fmt_ty(k_ty),
                                    self.fmt_ty(arg_tys[0])
                                ),
                                args[0].span,
                            ));
                        }
                        return self.types.bool;
                    }
                    (Type::Map(k_ty, _), "keys") => {
                        if !arg_tys.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("`keys` expects 0 arguments, found {}", arg_tys.len()),
                                span,
                            ));
                        }
                        return self.types.alloc(Type::Array(k_ty));
                    }
                    (Type::Set(elem), "insert" | "add" | "has" | "contains" | "remove") => {
                        if arg_tys.len() != 1 {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!(
                                    "`{}` expects 1 argument, found {}",
                                    method_name,
                                    arg_tys.len()
                                ),
                                span,
                            ));
                        } else if self.unify(elem, arg_tys[0]).is_none() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!(
                                    "mismatched set element type: expected `{}`, found `{}`",
                                    self.fmt_ty(elem),
                                    self.fmt_ty(arg_tys[0])
                                ),
                                args[0].span,
                            ));
                        }
                        return self.types.bool;
                    }
                    (Type::Set(elem), "values") => {
                        if !arg_tys.is_empty() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!("`values` expects 0 arguments, found {}", arg_tys.len()),
                                span,
                            ));
                        }
                        return self.types.alloc(Type::Array(elem));
                    }
                    _ => {}
                }
                let mut deref_obj = obj_ty;
                while let Type::Ref { inner, .. } = self.types.get(deref_obj).clone() {
                    deref_obj = inner;
                }
                if let Type::TypeParam(tp_sym) = self.types.get(deref_obj).clone() {
                    let bounds: Vec<Symbol> = self
                        .active_bounds
                        .iter()
                        .filter(|(p, _)| *p == tp_sym)
                        .map(|(_, tr)| *tr)
                        .collect();
                    for tr_sym in bounds {
                        if let Some(methods) = self.trait_methods.get(&tr_sym).cloned()
                            && let Some((_, params, ret)) =
                                methods.iter().find(|(mn, _, _)| *mn == *field)
                        {
                            let expected_args = &params[1..];
                            if expected_args.len() != arg_tys.len() {
                                self.diags.push(Diagnostic::error(
                                    "E0308",
                                    format!(
                                        "method expects {} argument(s), found {}",
                                        expected_args.len(),
                                        arg_tys.len()
                                    ),
                                    span,
                                ));
                                return *ret;
                            }
                            for ((pty, aty), aexpr) in
                                expected_args.iter().zip(arg_tys.iter()).zip(args.iter())
                            {
                                if self.unify(*pty, *aty).is_none() {
                                    self.diags.push(Diagnostic::error(
                                        "E0308",
                                        format!(
                                            "mismatched argument type: expected `{}`, found `{}`",
                                            self.fmt_ty(*pty),
                                            self.fmt_ty(*aty)
                                        ),
                                        aexpr.span,
                                    ));
                                }
                            }
                            return *ret;
                        }
                    }
                }
                let (type_def, type_args) = match self.types.get(deref_obj).clone() {
                    Type::Struct(d) | Type::Enum(d) => (Some(d), Vec::new()),
                    Type::Applied { base, args } => (Some(base), args),
                    _ => (None, Vec::new()),
                };
                if let Some(td) = type_def
                    && let Some(&method_def) = self.resolution.methods.get(&(td, *field))
                {
                    let fn_ty = self.def_types[&method_def];
                    if let Type::Function { params, ret } = self.types.get(fn_ty).clone() {
                        let mut subst = HashMap::new();
                        if !type_args.is_empty()
                            && let Some(gps) = self.generic_params.get(&td)
                        {
                            for (gp, ta) in gps.iter().zip(type_args.iter()) {
                                subst.insert(*gp, *ta);
                            }
                        }
                        let expected_args: Vec<TypeId> = params[1..]
                            .iter()
                            .map(|p| self.substitute(*p, &subst))
                            .collect();
                        let inst_ret = self.substitute(ret, &subst);
                        if expected_args.len() != arg_tys.len() {
                            self.diags.push(Diagnostic::error(
                                "E0308",
                                format!(
                                    "method expects {} argument(s), found {}",
                                    expected_args.len(),
                                    arg_tys.len()
                                ),
                                span,
                            ));
                            return inst_ret;
                        }
                        for ((pty, aty), aexpr) in
                            expected_args.iter().zip(arg_tys.iter()).zip(args.iter())
                        {
                            if self.unify(*pty, *aty).is_none() {
                                self.diags.push(Diagnostic::error(
                                    "E0308",
                                    format!(
                                        "mismatched argument type: expected `{}`, found `{}`",
                                        self.fmt_ty(*pty),
                                        self.fmt_ty(*aty)
                                    ),
                                    aexpr.span,
                                ));
                            }
                        }
                        self.node_types.insert(callee.id, fn_ty);
                        return inst_ret;
                    }
                }
                let m_str = self.interner.resolve(*field);
                self.diags.push(Diagnostic::error(
                    "E0301",
                    format!("no method `{}` on type `{}`", m_str, self.fmt_ty(obj_ty)),
                    *field_span,
                ));
                return self.types.error;
            }
        }

        if let ExprKind::Var(_) = callee.kind
            && let Some(&def_id) = self.resolution.node_to_def.get(&callee.id)
        {
            match self.resolution.def(def_id).kind {
                DefKind::BuiltinPrint => {
                    if arg_tys.len() != 1 {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!("`print` expects 1 argument, found {}", arg_tys.len()),
                            span,
                        ));
                    }
                    return self.types.unit;
                }
                DefKind::BuiltinAssert => {
                    if arg_tys.len() != 1 {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!("`assert` expects 1 argument, found {}", arg_tys.len()),
                            span,
                        ));
                    } else if arg_tys[0] != self.types.bool && arg_tys[0] != self.types.error {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!(
                                "`assert` expects `Bool`, found `{}`",
                                self.fmt_ty(arg_tys[0])
                            ),
                            args[0].span,
                        ));
                    }
                    return self.types.unit;
                }
                DefKind::BuiltinPanic => {
                    if arg_tys.len() != 1 {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!("`panic` expects 1 argument, found {}", arg_tys.len()),
                            span,
                        ));
                    } else if arg_tys[0] != self.types.string && arg_tys[0] != self.types.error {
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!(
                                "`panic` expects `String`, found `{}`",
                                self.fmt_ty(arg_tys[0])
                            ),
                            args[0].span,
                        ));
                    }
                    return self.types.never;
                }
                _ => {}
            }
        }

        let callee_ty = self.check_expr(callee);
        if callee_ty == self.types.error {
            return self.types.error;
        }
        let Type::Function { params, ret } = self.types.get(callee_ty).clone() else {
            self.diags.push(Diagnostic::error(
                "E0308",
                format!("expected function, found `{}`", self.fmt_ty(callee_ty)),
                callee.span,
            ));
            return self.types.error;
        };

        if params.len() != args.len() {
            self.diags.push(Diagnostic::error(
                "E0308",
                format!(
                    "function expects {} argument(s), found {}",
                    params.len(),
                    args.len()
                ),
                span,
            ));
            return ret;
        }

        // Generic type parameter inference from arguments + return hint
        let mut subst = HashMap::new();
        for (pty, aty) in params.iter().zip(arg_tys.iter()) {
            self.infer_subst(*pty, *aty, &mut subst);
        }
        if let Some(h) = hint {
            self.infer_subst(ret, h, &mut subst);
        }
        if let ExprKind::Var(_) = callee.kind
            && let Some(&fn_def) = self.resolution.node_to_def.get(&callee.id)
            && let Some(bounds) = self.fn_bounds.get(&fn_def).cloned()
        {
            for (tp_sym, tr_sym) in bounds {
                if let Some(&conc_ty) = subst.get(&tp_sym)
                    && conc_ty != self.types.error
                {
                    let ok = match self.types.get(conc_ty) {
                        Type::Struct(td) | Type::Enum(td) | Type::Applied { base: td, .. } => {
                            self.resolution.trait_impls.contains(&(*td, tr_sym))
                        }
                        Type::TypeParam(other) => self.active_bounds.contains(&(*other, tr_sym)),
                        _ => false,
                    };
                    if !ok {
                        let tr_name = self.interner.resolve(tr_sym);
                        self.diags.push(Diagnostic::error(
                            "E0308",
                            format!(
                                "type `{}` does not implement trait `{}`",
                                self.fmt_ty(conc_ty),
                                tr_name
                            ),
                            span,
                        ));
                    }
                }
            }
        }
        let inst_params: Vec<TypeId> = params.iter().map(|p| self.substitute(*p, &subst)).collect();
        let inst_ret = self.substitute(ret, &subst);

        // Re-check closure arguments with parameter type hints if needed
        let mut final_arg_tys = arg_tys;
        for (idx, (param_ty, arg_expr)) in inst_params.iter().zip(args.iter()).enumerate() {
            if matches!(arg_expr.kind, ExprKind::Closure { .. }) {
                final_arg_tys[idx] = self.check_expr_with_hint(arg_expr, Some(*param_ty));
            }
        }

        for ((param_ty, arg_ty), arg_expr) in inst_params
            .iter()
            .zip(final_arg_tys.iter())
            .zip(args.iter())
        {
            if self.unify(*param_ty, *arg_ty).is_none() {
                self.diags.push(Diagnostic::error(
                    "E0308",
                    format!(
                        "mismatched argument type: expected `{}`, found `{}`",
                        self.fmt_ty(*param_ty),
                        self.fmt_ty(*arg_ty)
                    ),
                    arg_expr.span,
                ));
            }
        }

        if let ExprKind::Var(_) = callee.kind
            && let Some(&fn_def) = self.resolution.node_to_def.get(&callee.id)
            && let Some(modes) = self.resolution.fn_param_modes.get(&fn_def)
        {
            for (mode, arg_expr) in modes.iter().zip(args.iter()) {
                if *mode == ParamMode::Mut {
                    let is_mut = self.root_var_def(arg_expr).is_some_and(|d| {
                        matches!(
                            self.resolution.def(d).kind,
                            DefKind::Local { mutable: true }
                                | DefKind::Param {
                                    mode: ParamMode::Mut
                                }
                        )
                    });
                    if !is_mut {
                        self.diags.push(Diagnostic::error(
                            "E0384",
                            "argument passed to `mut` parameter must be a mutable variable",
                            arg_expr.span,
                        ));
                    }
                }
            }
        }
        inst_ret
    }

    fn infer_subst(&self, pat: TypeId, concrete: TypeId, subst: &mut HashMap<Symbol, TypeId>) {
        if concrete == self.types.error {
            return;
        }
        match (
            self.types.get(pat).clone(),
            self.types.get(concrete).clone(),
        ) {
            (Type::TypeParam(sym), _) => {
                if !matches!(self.types.get(concrete), Type::TypeParam(_)) {
                    subst.entry(sym).or_insert(concrete);
                }
            }
            (Type::Array(pa), Type::Array(ca)) => self.infer_subst(pa, ca, subst),
            (Type::Future(pf), Type::Future(cf)) => self.infer_subst(pf, cf, subst),
            (Type::Map(pk, pv), Type::Map(ck, cv)) => {
                self.infer_subst(pk, ck, subst);
                self.infer_subst(pv, cv, subst);
            }
            (Type::Set(pt), Type::Set(ct)) => self.infer_subst(pt, ct, subst),
            (
                Type::Ref {
                    mutable: pm,
                    inner: pi,
                },
                Type::Ref {
                    mutable: cm,
                    inner: ci,
                },
            ) if pm == cm => self.infer_subst(pi, ci, subst),
            (Type::Tuple(pas), Type::Tuple(cas)) if pas.len() == cas.len() => {
                for (p, c) in pas.iter().zip(cas.iter()) {
                    self.infer_subst(*p, *c, subst);
                }
            }
            (
                Type::Applied {
                    base: pb,
                    args: pas,
                },
                Type::Applied {
                    base: cb,
                    args: cas,
                },
            ) if pb == cb && pas.len() == cas.len() => {
                for (p, c) in pas.iter().zip(cas.iter()) {
                    self.infer_subst(*p, *c, subst);
                }
            }
            (
                Type::Function {
                    params: pps,
                    ret: pr,
                },
                Type::Function {
                    params: cps,
                    ret: cr,
                },
            ) if pps.len() == cps.len() => {
                for (p, c) in pps.iter().zip(cps.iter()) {
                    self.infer_subst(*p, *c, subst);
                }
                self.infer_subst(pr, cr, subst);
            }
            _ => {}
        }
    }

    fn substitute(&mut self, ty: TypeId, subst: &HashMap<Symbol, TypeId>) -> TypeId {
        if subst.is_empty() {
            return ty;
        }
        match self.types.get(ty).clone() {
            Type::TypeParam(sym) => subst.get(&sym).copied().unwrap_or(ty),
            Type::Array(e) => {
                let se = self.substitute(e, subst);
                self.types.alloc(Type::Array(se))
            }
            Type::Future(e) => {
                let se = self.substitute(e, subst);
                self.types.alloc(Type::Future(se))
            }
            Type::Map(k, v) => {
                let sk = self.substitute(k, subst);
                let sv = self.substitute(v, subst);
                self.types.alloc(Type::Map(sk, sv))
            }
            Type::Set(e) => {
                let se = self.substitute(e, subst);
                self.types.alloc(Type::Set(se))
            }
            Type::Ref { mutable, inner } => {
                let si = self.substitute(inner, subst);
                self.types.alloc(Type::Ref { mutable, inner: si })
            }
            Type::Tuple(es) => {
                let ses: Vec<TypeId> = es.iter().map(|e| self.substitute(*e, subst)).collect();
                self.types.alloc(Type::Tuple(ses))
            }
            Type::Applied { base, args } => {
                let sargs: Vec<TypeId> = args.iter().map(|a| self.substitute(*a, subst)).collect();
                self.types.alloc(Type::Applied { base, args: sargs })
            }
            Type::Function { params, ret } => {
                let sps: Vec<TypeId> = params.iter().map(|p| self.substitute(*p, subst)).collect();
                let sr = self.substitute(ret, subst);
                self.types.alloc(Type::Function {
                    params: sps,
                    ret: sr,
                })
            }
            _ => ty,
        }
    }

    fn check_try(&mut self, inner: &Expr, span: Span) -> TypeId {
        let inner_ty = self.check_expr(inner);
        if inner_ty == self.types.error {
            return self.types.error;
        }
        let Type::Applied { base, args } = self.types.get(inner_ty).clone() else {
            self.diags.push(Diagnostic::error(
                "E0311",
                format!(
                    "`?` operator requires `Option<T>` or `Result<T, E>`, found `{}`",
                    self.fmt_ty(inner_ty)
                ),
                span,
            ));
            return self.types.error;
        };
        if Some(base) == self.resolution.option_def && args.len() == 1 {
            match self.types.get(self.current_ret).clone() {
                Type::Applied { base: rb, .. } if Some(rb) == self.resolution.option_def => args[0],
                _ => {
                    self.diags.push(Diagnostic::error(
                        "E0311",
                        "cannot use `?` on `Option` in a function that does not return `Option`",
                        span,
                    ));
                    self.types.error
                }
            }
        } else if Some(base) == self.resolution.result_def && args.len() == 2 {
            match self.types.get(self.current_ret).clone() {
                Type::Applied {
                    base: rb,
                    args: rargs,
                } if Some(rb) == self.resolution.result_def && rargs.len() == 2 => {
                    if self.unify(args[1], rargs[1]).is_none() {
                        self.diags.push(Diagnostic::error(
                            "E0311",
                            format!(
                                "incompatible error type in `?`: expected `{}`, found `{}`",
                                self.fmt_ty(rargs[1]),
                                self.fmt_ty(args[1])
                            ),
                            span,
                        ));
                    }
                    args[0]
                }
                _ => {
                    self.diags.push(Diagnostic::error(
                        "E0311",
                        "cannot use `?` on `Result` in a function that does not return `Result`",
                        span,
                    ));
                    self.types.error
                }
            }
        } else {
            self.diags.push(Diagnostic::error(
                "E0311",
                format!(
                    "`?` operator requires `Option<T>` or `Result<T, E>`, found `{}`",
                    self.fmt_ty(inner_ty)
                ),
                span,
            ));
            self.types.error
        }
    }

    fn check_closure(
        &mut self,
        params: &[ClosureParam],
        body: &Expr,
        hint: Option<TypeId>,
        _span: Span,
    ) -> TypeId {
        let hint_parts = hint.and_then(|h| match self.types.get(h).clone() {
            Type::Function { params, ret } => Some((params, ret)),
            _ => None,
        });
        let mut ptys = Vec::with_capacity(params.len());
        for (idx, p) in params.iter().enumerate() {
            let pty = if let Some(ty_expr) = &p.ty {
                self.resolve_type_expr(ty_expr)
            } else if let Some((ref hp, _)) = hint_parts {
                hp.get(idx).copied().unwrap_or(self.types.error)
            } else {
                self.diags.push(Diagnostic::error(
                    "E0308",
                    format!(
                        "cannot infer type for closure parameter `{}`; add a type annotation",
                        self.interner.resolve(p.name)
                    ),
                    p.span,
                ));
                self.types.error
            };
            if let Some(&def_id) = self.resolution.node_to_def.get(&p.id) {
                self.def_types.insert(def_id, pty);
            }
            ptys.push(pty);
        }
        let ret_hint =
            hint_parts.and_then(|(_, r)| if r == self.types.error { None } else { Some(r) });
        let rty = self.check_expr_with_hint(body, ret_hint);
        self.types.alloc(Type::Function {
            params: ptys,
            ret: rty,
        })
    }

    fn check_pipe(&mut self, lhs: &Expr, rhs: &Expr, span: Span) -> TypeId {
        let lhs_ty = self.check_expr(lhs);
        if let ExprKind::Call { callee, args } = &rhs.kind {
            let callee_ty = self.check_expr(callee);
            if callee_ty == self.types.error {
                return self.types.error;
            }
            let Type::Function { params, ret } = self.types.get(callee_ty).clone() else {
                self.diags.push(Diagnostic::error(
                    "E0308",
                    format!(
                        "expected function in pipeline, found `{}`",
                        self.fmt_ty(callee_ty)
                    ),
                    callee.span,
                ));
                return self.types.error;
            };
            let total = 1 + args.len();
            if params.len() != total {
                self.diags.push(Diagnostic::error(
                    "E0308",
                    format!(
                        "function expects {} argument(s), found {}",
                        params.len(),
                        total
                    ),
                    span,
                ));
                return ret;
            }
            if self.unify(params[0], lhs_ty).is_none() {
                self.diags.push(Diagnostic::error(
                    "E0308",
                    format!(
                        "mismatched piped argument: expected `{}`, found `{}`",
                        self.fmt_ty(params[0]),
                        self.fmt_ty(lhs_ty)
                    ),
                    lhs.span,
                ));
            }
            for (pty, arg) in params[1..].iter().zip(args.iter()) {
                let aty = self.check_expr_with_hint(arg, Some(*pty));
                if self.unify(*pty, aty).is_none() {
                    self.diags.push(Diagnostic::error(
                        "E0308",
                        format!(
                            "mismatched argument type: expected `{}`, found `{}`",
                            self.fmt_ty(*pty),
                            self.fmt_ty(aty)
                        ),
                        arg.span,
                    ));
                }
            }
            ret
        } else {
            let rhs_ty = self.check_expr(rhs);
            if rhs_ty == self.types.error {
                return self.types.error;
            }
            let Type::Function { params, ret } = self.types.get(rhs_ty).clone() else {
                self.diags.push(Diagnostic::error(
                    "E0308",
                    format!(
                        "expected function in pipeline, found `{}`",
                        self.fmt_ty(rhs_ty)
                    ),
                    rhs.span,
                ));
                return self.types.error;
            };
            if params.len() != 1 {
                self.diags.push(Diagnostic::error(
                    "E0308",
                    format!("function expects {} argument(s), found 1", params.len()),
                    span,
                ));
                return ret;
            }
            if self.unify(params[0], lhs_ty).is_none() {
                self.diags.push(Diagnostic::error(
                    "E0308",
                    format!(
                        "mismatched piped argument: expected `{}`, found `{}`",
                        self.fmt_ty(params[0]),
                        self.fmt_ty(lhs_ty)
                    ),
                    lhs.span,
                ));
            }
            ret
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;
    use crate::parser::parse;
    use crate::resolve::resolve_program;
    use crate::source::SourceMap;

    fn check(src: &str) -> DiagnosticBag {
        let mut sm = SourceMap::new();
        let fid = sm.add_file("test.swan", src);
        let mut interner = StringInterner::new();
        let mut diags = DiagnosticBag::new();
        let tokens = lex(fid, src, &mut interner, &mut diags);
        let prog = parse(&tokens, &mut interner, &mut diags);
        let res = resolve_program(&prog, &mut interner, &mut diags);
        let _tc = typecheck_program(&prog, &res, &interner, &mut diags);
        diags
    }

    #[test]
    fn typechecks_factorial() {
        let src = r#"fn factorial(n: Int) -> Int {
    if n <= 1 {
        return 1
    }
    n * factorial(n - 1)
}

fn main() {
    result := factorial(5)
    print(result)
}
"#;
        let diags = check(src);
        assert!(!diags.has_errors());
    }

    #[test]
    fn rejects_non_exhaustive_match() {
        let src = r#"enum Status {
    Pending
    Running
    Completed
}

fn main() {
    s := Status.Pending
    x := match s {
        Status.Pending => 1,
        Status.Running => 2,
    }
    print(x)
}
"#;
        let diags = check(src);
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0310");
    }

    #[test]
    fn rejects_int_float_mixing() {
        let diags = check("fn main() {\n    x := 1 + 2.5\n}\n");
        assert!(diags.has_errors());
    }

    #[test]
    fn rejects_assign_to_immutable() {
        let diags = check("fn main() {\n    x := 1\n    x = 2\n}\n");
        assert!(diags.has_errors());
        assert_eq!(diags.items()[0].code, "E0384");
    }

    #[test]
    fn rejects_non_bool_if_condition() {
        let diags = check("fn main() {\n    if 1 {\n        print(1)\n    }\n}\n");
        assert!(diags.has_errors());
    }
}
