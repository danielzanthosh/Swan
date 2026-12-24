use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;

use crate::ast::*;
use crate::diagnostics::{Diagnostic, DiagnosticBag};
use crate::driver::load_imports;
use crate::lexer::lex;
use crate::mir::lower_program;
use crate::ownership::check_ownership;
use crate::parser::parse_with_id_start;
use crate::resolve::{DefId, DefKind, ResolutionMap, resolve_program};
use crate::source::{SourceMap, Span, StringInterner, Symbol};
use crate::typecheck::{Type, TypeCheckResult, TypeId, typecheck_program};

pub fn compile_file_to_executable(
    entry_path: &Path,
    out_exe: &Path,
    release: bool,
) -> Result<(), String> {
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
    if !diags.has_errors() {
        let mir = lower_program(&program, &resolution);
        check_ownership(&mir, &resolution, &tc, &interner, &mut diags);
    }

    let main_sym = interner.intern("main");
    if let Some(&main_def) = resolution.functions_by_name.get(&main_sym) {
        if let Some(&main_ty_id) = tc.def_types.get(&main_def)
            && let Type::Function { params, ret } = tc.types.get(main_ty_id)
            && (!params.is_empty() || *ret != tc.types.unit)
        {
            diags.push(Diagnostic::error(
                "E0400",
                "`main` function must have signature `main()` returning `Unit`",
                resolution.def(main_def).span,
            ));
        }
    } else if !diags.has_errors() {
        diags.push(Diagnostic::error(
            "E0401",
            "`main` function not found",
            Span::new(fid, 0, 0),
        ));
    }

    if diags.has_errors() {
        return Err(diags.render_all(&sources));
    }

    let c_source = emit_c(&program, &resolution, &tc, &interner, main_sym)?;

    if let Some(parent) = out_exe.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("error: failed to create `{}`: {}\n", parent.display(), e))?;
    }

    let c_path = out_exe.with_extension("swan_gen.c");
    fs::write(&c_path, &c_source)
        .map_err(|e| format!("error: failed to write `{}`: {}\n", c_path.display(), e))?;

    let cc = find_c_compiler()?;
    let mut cmd = Command::new(&cc);
    cmd.arg("-std=c11");
    if release {
        cmd.arg("-O2");
    } else {
        cmd.arg("-O0").arg("-g");
    }
    cmd.arg("-w").arg(&c_path).arg("-o").arg(out_exe);
    if cfg!(windows) {
        cmd.arg("-lws2_32");
    } else {
        cmd.arg("-lm");
    }

    let output = cmd.output().map_err(|e| {
        let _ = fs::remove_file(&c_path);
        format!("error: failed to invoke C compiler `{}`: {}\n", cc, e)
    })?;

    let _ = fs::remove_file(&c_path);

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("error: native compilation failed:\n{}\n", stderr));
    }

    Ok(())
}

fn find_c_compiler() -> Result<String, String> {
    if let Ok(cc) = std::env::var("SWAN_CC") {
        return Ok(cc);
    }
    for candidate in ["gcc", "clang", "cc"] {
        if Command::new(candidate)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return Ok(candidate.to_owned());
        }
    }
    Err("error: no C compiler (`gcc`, `clang`, or `cc`) found in PATH; set `SWAN_CC` or install MinGW/GCC/Clang\n".to_owned())
}

fn emit_c(
    program: &Program,
    resolution: &ResolutionMap,
    tc: &TypeCheckResult,
    interner: &StringInterner,
    main_sym: Symbol,
) -> Result<String, String> {
    let mut cg = CGen {
        out: String::new(),
        resolution,
        tc,
        interner,
        main_sym,
        tmp_counter: 0,
        trampoline_counter: 0,
        mut_params: HashSet::new(),
        emitted_types: HashSet::new(),
        emitted_mono_fns: HashSet::new(),
        fn_asts: HashMap::new(),
        current_subst: HashMap::new(),
        current_ret_c: String::new(),
        type_defs: String::new(),
        fn_decls: String::new(),
        fn_defs: String::new(),
    };
    cg.generate(program)?;
    Ok(cg.out)
}

struct CGen<'a> {
    out: String,
    resolution: &'a ResolutionMap,
    tc: &'a TypeCheckResult,
    interner: &'a StringInterner,
    main_sym: Symbol,
    tmp_counter: usize,
    trampoline_counter: usize,
    mut_params: HashSet<DefId>,
    emitted_types: HashSet<String>,
    emitted_mono_fns: HashSet<String>,
    fn_asts: HashMap<DefId, &'a FnDecl>,
    current_subst: HashMap<Symbol, TypeId>,
    current_ret_c: String,
    type_defs: String,
    fn_decls: String,
    fn_defs: String,
}

impl<'a> CGen<'a> {
    fn next_tmp(&mut self) -> String {
        let id = self.tmp_counter;
        self.tmp_counter += 1;
        format!("_sw_t{}", id)
    }

    fn next_tramp(&mut self) -> usize {
        let id = self.trampoline_counter;
        self.trampoline_counter += 1;
        id
    }

    fn sym(&self, s: Symbol) -> &str {
        self.interner.resolve(s)
    }

    fn resolve_ty_id(&self, ty_id: TypeId) -> TypeId {
        let mut cur = ty_id;
        for _ in 0..16 {
            if let Type::TypeParam(sym) = self.tc.types.get(cur)
                && let Some(&rep) = self.current_subst.get(sym)
                && rep != cur
            {
                cur = rep;
                continue;
            }
            break;
        }
        cur
    }

    fn effective_type(&self, ty_id: TypeId) -> Type {
        self.tc.types.get(self.resolve_ty_id(ty_id)).clone()
    }

    fn type_mangle_key(&self, ty_id: TypeId) -> String {
        match self.effective_type(ty_id) {
            Type::Int => "I".to_owned(),
            Type::Float => "F".to_owned(),
            Type::Bool => "B".to_owned(),
            Type::Char => "C".to_owned(),
            Type::String => "S".to_owned(),
            Type::Unit | Type::Never | Type::Error => "U".to_owned(),
            Type::Range => "R".to_owned(),
            Type::Struct(d) => format!("st{}", d.0),
            Type::Enum(d) => format!("en{}", d.0),
            Type::Array(elem) => format!("ar_{}", self.type_mangle_key(elem)),
            Type::Tuple(elems) => format!(
                "tu_{}_",
                elems
                    .iter()
                    .map(|e| self.type_mangle_key(*e))
                    .collect::<Vec<_>>()
                    .join("_")
            ),
            Type::Applied { base, args } => format!(
                "ap{}_{}_",
                base.0,
                args.iter()
                    .map(|a| self.type_mangle_key(*a))
                    .collect::<Vec<_>>()
                    .join("_")
            ),
            Type::Function { params, ret } => format!(
                "fn_{}_r_{}",
                params
                    .iter()
                    .map(|p| self.type_mangle_key(*p))
                    .collect::<Vec<_>>()
                    .join("_"),
                self.type_mangle_key(ret)
            ),
            Type::Ref { mutable, inner } => format!(
                "rf{}_{}",
                if mutable { "m" } else { "c" },
                self.type_mangle_key(inner)
            ),
            Type::Future(inner) => format!("fu_{}", self.type_mangle_key(inner)),
            Type::Map(k, v) => {
                format!("mp_{}_{}", self.type_mangle_key(k), self.type_mangle_key(v))
            }
            Type::Set(t) => format!("se_{}", self.type_mangle_key(t)),
            Type::TypeParam(sym) => format!("tp{}", sym.0),
        }
    }

    fn c_type(&mut self, ty_id: TypeId) -> String {
        match self.effective_type(ty_id) {
            Type::Int => "int64_t".to_owned(),
            Type::Float => "double".to_owned(),
            Type::Bool => "bool".to_owned(),
            Type::Char => "uint32_t".to_owned(),
            Type::String => "const char*".to_owned(),
            Type::Unit | Type::Never | Type::Error => "swan_unit_t".to_owned(),
            Type::Range => "swan_range_t".to_owned(),
            Type::Struct(def_id) => format!("swan_struct_{}", def_id.0),
            Type::Enum(def_id) => format!("swan_enum_{}", def_id.0),
            Type::Applied { base, args } => {
                let keys: Vec<String> = args.iter().map(|a| self.type_mangle_key(*a)).collect();
                let cname = format!("swan_app_{}_{}", base.0, keys.join("_"));
                let resolved_args: Vec<TypeId> =
                    args.iter().map(|a| self.resolve_ty_id(*a)).collect();
                if self.tc.struct_fields.contains_key(&base) {
                    self.ensure_applied_struct_def(&cname, base, &resolved_args);
                } else {
                    self.ensure_applied_enum_def(&cname, base, &resolved_args);
                }
                cname
            }
            Type::Array(elem) => {
                let cname = format!("swan_arr_{}", self.type_mangle_key(elem));
                self.ensure_array_def(&cname, elem);
                cname
            }
            Type::Tuple(elems) => {
                let keys: Vec<String> = elems.iter().map(|e| self.type_mangle_key(*e)).collect();
                let cname = format!("swan_tup_{}", keys.join("_"));
                self.ensure_tuple_def(&cname, &elems);
                cname
            }
            Type::Function { params, ret } => {
                let pkeys: Vec<String> = params.iter().map(|p| self.type_mangle_key(*p)).collect();
                let rkey = self.type_mangle_key(ret);
                let cname = format!("swan_fnptr_{}_{}", pkeys.join("_"), rkey);
                self.ensure_fnptr_def(&cname, &params, ret);
                cname
            }
            Type::Ref { inner, .. } => format!("{}*", self.c_type(inner)),
            Type::Future(inner) => {
                let cname = format!("swan_future_{}", self.type_mangle_key(inner));
                self.ensure_future_def(&cname, inner);
                cname
            }
            Type::Map(k, v) => {
                let cname = format!(
                    "swan_gmap_{}_{}",
                    self.type_mangle_key(k),
                    self.type_mangle_key(v)
                );
                self.ensure_map_def(&cname, k, v);
                cname
            }
            Type::Set(t) => {
                let cname = format!("swan_gset_{}", self.type_mangle_key(t));
                self.ensure_set_def(&cname, t);
                cname
            }
            Type::TypeParam(_) => "int64_t".to_owned(),
        }
    }

    fn ensure_eq_fn(&mut self, ty_id: TypeId) -> String {
        let key = self.type_mangle_key(ty_id);
        let fname = format!("swan_eq_{}", key);
        if !self.emitted_types.insert(fname.clone()) {
            return fname;
        }
        let cty = self.c_type(ty_id);
        let body = match self.effective_type(ty_id) {
            Type::String => "return strcmp(a, b) == 0;".to_owned(),
            Type::Int | Type::Float | Type::Bool | Type::Char => "return a == b;".to_owned(),
            _ => "return memcmp(&a, &b, sizeof(a)) == 0;".to_owned(),
        };
        let _ = writeln!(
            self.fn_defs,
            "static inline bool {}({} a, {} b) {{ {} }}\n",
            fname, cty, cty, body
        );
        fname
    }

    fn ensure_map_def(&mut self, cname: &str, k_ty: TypeId, v_ty: TypeId) {
        if !self.emitted_types.insert(cname.to_owned()) {
            return;
        }
        let kc = self.c_type(k_ty);
        let vc = self.c_type(v_ty);
        let eq_fn = self.ensure_eq_fn(k_ty);
        let _ = writeln!(
            self.type_defs,
            "typedef struct {{ {kc} key; {vc} val; }} {cname}_kv;\ntypedef struct {{ {cname}_kv* items; size_t len; size_t cap; }} {cname};",
        );
        let _ = writeln!(
            self.fn_defs,
            "static inline void {cname}_set({cname}* m, {kc} k, {vc} v) {{\n    for (size_t i = 0; i < m->len; i++) {{ if ({eq_fn}(m->items[i].key, k)) {{ m->items[i].val = v; return; }} }}\n    if (m->len >= m->cap) {{ m->cap = m->cap ? m->cap * 2 : 8; m->items = ({cname}_kv*)realloc(m->items, m->cap * sizeof({cname}_kv)); }}\n    m->items[m->len++] = ({cname}_kv){{ k, v }};\n}}\nstatic inline bool {cname}_has(const {cname}* m, {kc} k) {{\n    for (size_t i = 0; i < m->len; i++) {{ if ({eq_fn}(m->items[i].key, k)) return true; }}\n    return false;\n}}\nstatic inline bool {cname}_try_get(const {cname}* m, {kc} k, {vc}* out) {{\n    for (size_t i = 0; i < m->len; i++) {{ if ({eq_fn}(m->items[i].key, k)) {{ *out = m->items[i].val; return true; }} }}\n    return false;\n}}\nstatic inline bool {cname}_remove({cname}* m, {kc} k) {{\n    for (size_t i = 0; i < m->len; i++) {{ if ({eq_fn}(m->items[i].key, k)) {{ m->items[i] = m->items[--m->len]; return true; }} }}\n    return false;\n}}\n",
        );
    }

    fn ensure_set_def(&mut self, cname: &str, t_ty: TypeId) {
        if !self.emitted_types.insert(cname.to_owned()) {
            return;
        }
        let tc = self.c_type(t_ty);
        let eq_fn = self.ensure_eq_fn(t_ty);
        let _ = writeln!(
            self.type_defs,
            "typedef struct {{ {tc}* items; size_t len; size_t cap; }} {cname};",
        );
        let _ = writeln!(
            self.fn_defs,
            "static inline bool {cname}_insert({cname}* s, {tc} v) {{\n    for (size_t i = 0; i < s->len; i++) {{ if ({eq_fn}(s->items[i], v)) return false; }}\n    if (s->len >= s->cap) {{ s->cap = s->cap ? s->cap * 2 : 8; s->items = ({tc}*)realloc(s->items, s->cap * sizeof({tc})); }}\n    s->items[s->len++] = v;\n    return true;\n}}\nstatic inline bool {cname}_has(const {cname}* s, {tc} v) {{\n    for (size_t i = 0; i < s->len; i++) {{ if ({eq_fn}(s->items[i], v)) return true; }}\n    return false;\n}}\nstatic inline bool {cname}_remove({cname}* s, {tc} v) {{\n    for (size_t i = 0; i < s->len; i++) {{ if ({eq_fn}(s->items[i], v)) {{ s->items[i] = s->items[--s->len]; return true; }} }}\n    return false;\n}}\n",
        );
    }

    fn ensure_future_def(&mut self, cname: &str, inner: TypeId) {
        if !self.emitted_types.insert(cname.to_owned()) {
            return;
        }
        let inner_c = self.c_type(inner);
        let _ = writeln!(
            self.type_defs,
            "typedef struct {{ void* ctx; {} (*join)(void*); }} {};",
            inner_c, cname
        );
    }

    fn ensure_fnptr_def(&mut self, cname: &str, params: &[TypeId], ret: TypeId) {
        if !self.emitted_types.insert(cname.to_owned()) {
            return;
        }
        let ret_c = self.c_type(ret);
        let mut p_cs = vec!["void*".to_owned()];
        for p in params {
            p_cs.push(self.c_type(*p));
        }
        let _ = writeln!(
            self.type_defs,
            "typedef struct {{ {} (*fn)({}); void* env; }} {};",
            ret_c,
            p_cs.join(", "),
            cname
        );
    }

    fn ensure_applied_struct_def(&mut self, cname: &str, base: DefId, args: &[TypeId]) {
        if !self.emitted_types.insert(cname.to_owned()) {
            return;
        }
        let prev_subst = self.current_subst.clone();
        let mut subst = HashMap::new();
        if let Some(gps) = self.tc.generic_params.get(&base) {
            for (gp, arg) in gps.iter().zip(args.iter()) {
                subst.insert(*gp, *arg);
            }
        }
        self.current_subst = subst;
        let fields = self
            .tc
            .struct_fields
            .get(&base)
            .cloned()
            .unwrap_or_default();
        let mut fstr = String::new();
        if fields.is_empty() {
            fstr.push_str("char _empty; ");
        } else {
            for (fname, fty) in fields {
                let fc = self.c_type(fty);
                let _ = write!(fstr, "{} {}; ", fc, self.sym(fname));
            }
        }
        self.current_subst = prev_subst;
        let _ = writeln!(self.type_defs, "typedef struct {{ {}}} {};", fstr, cname);
    }

    fn ensure_array_def(&mut self, cname: &str, elem: TypeId) {
        if !self.emitted_types.insert(cname.to_owned()) {
            return;
        }
        let elem_c = self.c_type(elem);
        let _ = writeln!(
            self.type_defs,
            "typedef struct {{ int64_t len; int64_t cap; {}* data; }} {};",
            elem_c, cname
        );
        let _ = writeln!(
            self.type_defs,
            "static inline void {}_push({}* a, {} v) {{ if (a->len >= a->cap) {{ a->cap = a->cap ? a->cap * 2 : 8; a->data = ({}*)realloc(a->data, (size_t)a->cap * sizeof({})); }} a->data[a->len++] = v; }}",
            cname, cname, elem_c, elem_c, elem_c
        );
        let _ = writeln!(
            self.type_defs,
            "static inline {} {}_get({} a, int64_t i) {{ if (i < 0 || i >= a.len) {{ fprintf(stderr, \"panic: index out of bounds\\n\"); exit(1); }} return a.data[i]; }}",
            elem_c, cname, cname
        );
    }

    /// Emit C code printing a value without a trailing newline, mirroring
    /// the interpreter's `Display` for `Value`: arrays/tuples print their
    /// elements recursively, other composites print the same placeholders
    /// the interpreter uses (`<enum>`, `<struct>`, ...).
    fn emit_composite_print(&mut self, out: &mut String, ind: &str, val: &str, ty: TypeId) {
        match self.effective_type(ty) {
            Type::Int => {
                let _ = writeln!(out, "{}printf(\"%\" PRId64, {});", ind, val);
            }
            Type::Float => {
                let _ = writeln!(out, "{}printf(\"%g\", {});", ind, val);
            }
            Type::Bool => {
                let _ = writeln!(
                    out,
                    "{}printf(\"%s\", ({}) ? \"true\" : \"false\");",
                    ind, val
                );
            }
            Type::Char => {
                let _ = writeln!(out, "{}printf(\"%c\", (int)({}));", ind, val);
            }
            Type::String => {
                let _ = writeln!(out, "{}printf(\"%s\", {});", ind, val);
            }
            Type::Unit => {
                let _ = writeln!(out, "{}printf(\"()\");", ind);
            }
            Type::Enum(_) => {
                let _ = writeln!(out, "{}printf(\"<enum>\");", ind);
            }
            Type::Struct(_) => {
                let _ = writeln!(out, "{}printf(\"<struct>\");", ind);
            }
            Type::Applied { base, .. } => {
                let ph = if self.tc.struct_fields.contains_key(&base) {
                    "<struct>"
                } else {
                    "<enum>"
                };
                let _ = writeln!(out, "{}printf(\"{}\");", ind, ph);
            }
            Type::Function { .. } => {
                let _ = writeln!(out, "{}printf(\"<function>\");", ind);
            }
            Type::Ref { .. } => {
                let _ = writeln!(out, "{}printf(\"<ref>\");", ind);
            }
            Type::Future(_) => {
                let _ = writeln!(out, "{}printf(\"<future>\");", ind);
            }
            Type::Range => {
                let _ = writeln!(
                    out,
                    "{}printf(\"%\" PRId64 \"..%s\" \"%\" PRId64, ({v}).start, ({v}).inclusive ? \"=\" : \"\", ({v}).end);",
                    ind,
                    v = val
                );
            }
            Type::Map(k, v) => {
                let ktmp = self.next_tmp();
                let vtmp = self.next_tmp();
                let kcty = self.c_type(k);
                let vcty = self.c_type(v);
                let _ = writeln!(out, "{}printf(\"{{\");", ind);
                let _ = writeln!(
                    out,
                    "{}{{ for (int64_t _i = 0; _i < ({v}).len; _i++) {{ if (_i) printf(\", \");",
                    ind,
                    v = val
                );
                let _ = writeln!(
                    out,
                    "{}{} {} = ({v}).items[_i].key;",
                    ind,
                    kcty,
                    ktmp,
                    v = val
                );
                self.emit_composite_print(out, &format!("{ind}    "), &ktmp, k);
                let _ = writeln!(out, "printf(\": \");");
                let _ = writeln!(
                    out,
                    "{}{} {} = ({v}).items[_i].val;",
                    ind,
                    vcty,
                    vtmp,
                    v = val
                );
                self.emit_composite_print(out, &format!("{ind}    "), &vtmp, v);
                let _ = writeln!(out, "{}}} }}", ind);
                let _ = writeln!(out, "{}printf(\"}}\");", ind);
            }
            Type::Set(t) => {
                let tmp = self.next_tmp();
                let cty = self.c_type(t);
                let _ = writeln!(out, "{}printf(\"#{{\");", ind);
                let _ = writeln!(
                    out,
                    "{}{{ for (int64_t _i = 0; _i < ({v}).len; _i++) {{ if (_i) printf(\", \");",
                    ind,
                    v = val
                );
                let _ = writeln!(out, "{}{} {} = ({v}).items[_i];", ind, cty, tmp, v = val);
                self.emit_composite_print(out, &format!("{ind}    "), &tmp, t);
                let _ = writeln!(out, "{}}} }}", ind);
                let _ = writeln!(out, "{}printf(\"}}\");", ind);
            }
            Type::Array(elem) => {
                let etmp = self.next_tmp();
                let ecty = self.c_type(elem);
                let _ = writeln!(out, "{}printf(\"[\");", ind);
                let _ = writeln!(
                    out,
                    "{}{{ for (int64_t _i = 0; _i < ({v}).len; _i++) {{ if (_i) printf(\", \");",
                    ind,
                    v = val
                );
                let _ = writeln!(out, "{}{} {} = ({v}).data[_i];", ind, ecty, etmp, v = val);
                self.emit_composite_print(out, &format!("{ind}    "), &etmp, elem);
                let _ = writeln!(out, "{}}} }}", ind);
                let _ = writeln!(out, "{}printf(\"]\");", ind);
            }
            Type::Tuple(elems) => {
                let _ = writeln!(out, "{}printf(\"(\");", ind);
                for (idx, e) in elems.iter().enumerate() {
                    if idx > 0 {
                        let _ = writeln!(out, "{}printf(\", \");", ind);
                    }
                    let fval = format!("{}.f{}", val, idx);
                    self.emit_composite_print(out, ind, &fval, *e);
                }
                let _ = writeln!(out, "{}printf(\")\");", ind);
            }
            _ => {
                let _ = writeln!(out, "{}printf(\"<value>\");", ind);
            }
        }
    }

    fn ensure_tuple_def(&mut self, cname: &str, elems: &[TypeId]) {
        if !self.emitted_types.insert(cname.to_owned()) {
            return;
        }
        let mut fields = String::new();
        for (idx, e) in elems.iter().enumerate() {
            let et = self.c_type(*e);
            let _ = write!(fields, "{} f{}; ", et, idx);
        }
        let _ = writeln!(self.type_defs, "typedef struct {{ {}}} {};", fields, cname);
    }

    fn ensure_applied_enum_def(&mut self, cname: &str, base: DefId, args: &[TypeId]) {
        if !self.emitted_types.insert(cname.to_owned()) {
            return;
        }
        let prev_subst = self.current_subst.clone();
        let mut subst = HashMap::new();
        if let Some(gps) = self.tc.generic_params.get(&base) {
            for (gp, arg) in gps.iter().zip(args.iter()) {
                subst.insert(*gp, *arg);
            }
        }
        self.current_subst = subst;
        let variants = self
            .tc
            .enum_variants
            .get(&base)
            .cloned()
            .unwrap_or_default();
        let mut union_fields = String::from("int _dummy;");
        for (vidx, (_vname, _vdef, ftys)) in variants.iter().enumerate() {
            if !ftys.is_empty() {
                let mut inner = String::new();
                for (fidx, fty) in ftys.iter().enumerate() {
                    let fc = self.c_type(*fty);
                    let _ = write!(inner, "{} f{}; ", fc, fidx);
                }
                let _ = write!(union_fields, " struct {{ {}}} v{};", inner, vidx);
            }
        }
        self.current_subst = prev_subst;
        let _ = writeln!(
            self.type_defs,
            "typedef struct {{ int tag; union {{ {} }} data; }} {};",
            union_fields, cname
        );
    }

    fn unify_subst(&self, pat: TypeId, concrete: TypeId, subst: &mut HashMap<Symbol, TypeId>) {
        let resolved_conc = self.resolve_ty_id(concrete);
        match (
            self.tc.types.get(pat).clone(),
            self.tc.types.get(resolved_conc).clone(),
        ) {
            (Type::TypeParam(sym), _) => {
                subst.entry(sym).or_insert(resolved_conc);
            }
            (Type::Array(p), Type::Array(c)) => self.unify_subst(p, c, subst),
            (Type::Ref { inner: p, .. }, Type::Ref { inner: c, .. }) => {
                self.unify_subst(p, c, subst)
            }
            (Type::Tuple(ps), Type::Tuple(cs)) => {
                for (p, c) in ps.iter().zip(cs.iter()) {
                    self.unify_subst(*p, *c, subst);
                }
            }
            (Type::Applied { base: b1, args: a1 }, Type::Applied { base: b2, args: a2 })
                if b1 == b2 =>
            {
                for (p, c) in a1.iter().zip(a2.iter()) {
                    self.unify_subst(*p, *c, subst);
                }
            }
            (
                Type::Function {
                    params: p1,
                    ret: r1,
                },
                Type::Function {
                    params: p2,
                    ret: r2,
                },
            ) => {
                for (p, c) in p1.iter().zip(p2.iter()) {
                    self.unify_subst(*p, *c, subst);
                }
                self.unify_subst(r1, r2, subst);
            }
            _ => {}
        }
    }

    fn ensure_mono_fn(
        &mut self,
        def_id: DefId,
        subst: &HashMap<Symbol, TypeId>,
    ) -> Result<String, String> {
        let gps = self
            .tc
            .generic_params
            .get(&def_id)
            .cloned()
            .unwrap_or_default();
        if gps.is_empty() && subst.is_empty() {
            return Ok(self.fn_c_name(def_id));
        }
        let prev_subst = std::mem::replace(&mut self.current_subst, subst.clone());
        let suffix: Vec<String> = if gps.is_empty() {
            let mut keys: Vec<_> = subst.iter().collect();
            keys.sort_by_key(|(s, _)| s.0);
            keys.into_iter()
                .map(|(_, t)| self.type_mangle_key(*t))
                .collect()
        } else {
            gps.iter()
                .map(|g| {
                    subst
                        .get(g)
                        .map(|t| self.type_mangle_key(*t))
                        .unwrap_or_else(|| "I".to_owned())
                })
                .collect()
        };
        let cname = format!("swan_fn_{}_{}", def_id.0, suffix.join("_"));
        if self.emitted_mono_fns.insert(cname.clone()) {
            let prev_mut = std::mem::take(&mut self.mut_params);
            if let Some(&f) = self.fn_asts.get(&def_id) {
                self.emit_fn_named(f, &cname)?;
            }
            self.mut_params = prev_mut;
        }
        self.current_subst = prev_subst;
        Ok(cname)
    }

    fn fn_c_name(&self, def_id: DefId) -> String {
        format!("swan_fn_{}", def_id.0)
    }

    fn var_c_name(&self, def_id: DefId) -> String {
        format!("_sw_v{}", def_id.0)
    }

    fn generate(&mut self, program: &'a Program) -> Result<(), String> {
        self.out.push_str(
            "#define _POSIX_C_SOURCE 200809L\n\
             #ifdef _WIN32\n\
             #define WIN32_LEAN_AND_MEAN\n\
             #define NOMINMAX\n\
             #include <winsock2.h>\n\
             #include <ws2tcpip.h>\n\
             #include <windows.h>\n\
             #include <direct.h>\n\
             #include <io.h>\n\
             #include <fcntl.h>\n\
             #else\n\
             #include <time.h>\n\
             #include <unistd.h>\n\
             #include <pthread.h>\n\
             #include <sys/stat.h>\n\
             #include <sys/types.h>\n\
             #include <sys/socket.h>\n\
             #include <netdb.h>\n\
             #endif\n\
             #include <stdio.h>\n\
             #include <stdlib.h>\n\
             #include <stdint.h>\n\
             #include <stdbool.h>\n\
             #include <string.h>\n\
             #include <errno.h>\n\
             #include <inttypes.h>\n\
             #include <math.h>\n\
             #include <ctype.h>\n\n\
             static int swan_argc = 0;\n\
             static char** swan_argv = NULL;\n\n\
             static inline int64_t swan_std_time_now_ms(void) {\n\
             #ifdef _WIN32\n\
                 FILETIME ft;\n\
                 GetSystemTimeAsFileTime(&ft);\n\
                 uint64_t t = (((uint64_t)ft.dwHighDateTime) << 32) | (uint64_t)ft.dwLowDateTime;\n\
                 return (int64_t)((t - 116444736000000000ULL) / 10000ULL);\n\
             #else\n\
                 struct timespec ts;\n\
                 clock_gettime(CLOCK_REALTIME, &ts);\n\
                 return (int64_t)ts.tv_sec * 1000LL + (int64_t)(ts.tv_nsec / 1000000LL);\n\
             #endif\n\
             }\n\
             static inline void swan_std_time_sleep_ms(int64_t ms) {\n\
                 if (ms <= 0) return;\n\
             #ifdef _WIN32\n\
                 Sleep((DWORD)ms);\n\
             #else\n\
                 struct timespec req;\n\
                 req.tv_sec = (time_t)(ms / 1000LL);\n\
                 req.tv_nsec = (long)((ms % 1000LL) * 1000000LL);\n\
                 while (nanosleep(&req, &req) == -1 && errno == EINTR) {}\n\
             #endif\n\
             }\n\
             typedef struct { int64_t (*fn)(void*); void* env; int64_t result;\n\
             #ifdef _WIN32\n\
                 HANDLE thread;\n\
             #else\n\
                 pthread_t thread;\n\
             #endif\n\
             } swan_task_t;\n\
             #ifdef _WIN32\n\
             static DWORD WINAPI swan_task_entry(LPVOID arg) { swan_task_t* t = (swan_task_t*)arg; t->result = t->fn(t->env); return 0; }\n\
             #else\n\
             static void* swan_task_entry(void* arg) { swan_task_t* t = (swan_task_t*)arg; t->result = t->fn(t->env); return NULL; }\n\
             #endif\n\
             typedef struct { int64_t id; swan_task_t* task; int alive; int joined; } swan_task_slot_t;\n\
             static swan_task_slot_t* swan_task_slots = NULL;\n\
             static size_t swan_task_n = 0, swan_task_cap = 0;\n\
             static int64_t swan_task_next_id = 1;\n\
             static swan_task_slot_t* swan_task_find(int64_t h){ for(size_t i=0;i<swan_task_n;i++) if(swan_task_slots[i].id==h && swan_task_slots[i].alive) return &swan_task_slots[i]; return NULL;}\n\
             static void swan_task_fail(void){ fflush(stdout); fprintf(stderr, \"runtime error: invalid task handle\\n\"); exit(1);}\n\
             static inline int64_t swan_std_sync_spawn(int64_t (*fn)(void*), void* env) {\n\
                 swan_task_t* t = (swan_task_t*)malloc(sizeof(swan_task_t));\n\
                 if(!t){ fflush(stdout); fprintf(stderr, \"runtime error: out of memory\\n\"); exit(1);}\n\
                 t->fn = fn; t->env = env; t->result = 0;\n\
             #ifdef _WIN32\n\
                 t->thread = CreateThread(NULL, 0, swan_task_entry, t, 0, NULL);\n\
                 if(!t->thread){ free(t); fflush(stdout); fprintf(stderr, \"runtime error: thread creation failed\\n\"); exit(1);}\n\
             #else\n\
                 if(pthread_create(&t->thread, NULL, swan_task_entry, t)!=0){ free(t); fflush(stdout); fprintf(stderr, \"runtime error: thread creation failed\\n\"); exit(1);}\n\
             #endif\n\
                 if(swan_task_n==swan_task_cap){ size_t nc=swan_task_cap?swan_task_cap*2:16; swan_task_slot_t*np=realloc(swan_task_slots,nc*sizeof(swan_task_slot_t)); if(!np){ free(t); fflush(stdout); fprintf(stderr, \"runtime error: out of memory\\n\"); exit(1);} swan_task_slots=np; swan_task_cap=nc;}\n\
                 int64_t id=swan_task_next_id++;\n\
                 swan_task_slots[swan_task_n].id=id;\n\
                 swan_task_slots[swan_task_n].task=t;\n\
                 swan_task_slots[swan_task_n].alive=1;\n\
                 swan_task_slots[swan_task_n].joined=0;\n\
                 swan_task_n++;\n\
                 return id;\n\
             }\n\
             static inline int64_t swan_std_sync_join(int64_t handle) {\n\
                 swan_task_slot_t*s=swan_task_find(handle);\n\
                 if(!s) swan_task_fail();\n\
                 if(s->joined){ fflush(stdout); fprintf(stderr, \"runtime error: task already joined\\n\"); exit(1);}\n\
                 s->joined=1;\n\
                 swan_task_t* t=s->task;\n\
             #ifdef _WIN32\n\
                 WaitForSingleObject(t->thread, INFINITE);\n\
                 CloseHandle(t->thread);\n\
             #else\n\
                 pthread_join(t->thread, NULL);\n\
             #endif\n\
                 int64_t res = t->result; free(t); s->alive=0; return res;\n\
             }\n\
             typedef struct { int64_t id; int64_t val; int alive; } swan_box_slot_t;\n\
             static swan_box_slot_t* swan_box_slots = NULL;\n\
             static size_t swan_box_n = 0, swan_box_cap = 0;\n\
             static int64_t swan_box_next_id = 1;\n\
             static swan_box_slot_t* swan_box_find(int64_t h) { for (size_t i=0;i<swan_box_n;i++) if (swan_box_slots[i].id==h && swan_box_slots[i].alive) return &swan_box_slots[i]; return NULL; }\n\
             static void swan_box_fail(void) { fflush(stdout); fprintf(stderr, \"runtime error: invalid box handle (use-after-free, double-free, or forged handle)\\n\"); exit(1); }\n\
             static int64_t swan_box_new(int64_t v) { if (swan_box_n==swan_box_cap){ size_t nc=swan_box_cap?swan_box_cap*2:16; swan_box_slot_t* np=realloc(swan_box_slots,nc*sizeof(swan_box_slot_t)); if(!np){ fflush(stdout); fprintf(stderr,\"runtime error: out of memory\\n\"); exit(1);} swan_box_slots=np; swan_box_cap=nc;} int64_t id=swan_box_next_id++; swan_box_slots[swan_box_n].id=id; swan_box_slots[swan_box_n].val=v; swan_box_slots[swan_box_n].alive=1; swan_box_n++; return id; }\n\
             static int64_t swan_box_get(int64_t h){ swan_box_slot_t*s=swan_box_find(h); if(!s) swan_box_fail(); return s->val; }\n\
             static void swan_box_set(int64_t h,int64_t v){ swan_box_slot_t*s=swan_box_find(h); if(!s) swan_box_fail(); s->val=v; }\n\
             static void swan_box_free(int64_t h){ swan_box_slot_t*s=swan_box_find(h); if(!s) swan_box_fail(); s->alive=0; }\n\
             typedef struct { int64_t id; int64_t count; int64_t val; int alive; } swan_rc_slot_t;\n\
             static swan_rc_slot_t* swan_rc_slots = NULL;\n\
             static size_t swan_rc_n = 0, swan_rc_cap = 0;\n\
             static int64_t swan_rc_next_id = 1;\n\
             static swan_rc_slot_t* swan_rc_find(int64_t h){ for(size_t i=0;i<swan_rc_n;i++) if(swan_rc_slots[i].id==h && swan_rc_slots[i].alive) return &swan_rc_slots[i]; return NULL;}\n\
             static void swan_rc_fail(void){ fflush(stdout); fprintf(stderr,\"runtime error: invalid rc handle (use-after-drop, double-drop, or forged handle)\\n\"); exit(1);}\n\
             static int64_t swan_rc_new(int64_t v){ if(swan_rc_n==swan_rc_cap){ size_t nc=swan_rc_cap?swan_rc_cap*2:16; swan_rc_slot_t*np=realloc(swan_rc_slots,nc*sizeof(swan_rc_slot_t)); if(!np){ fflush(stdout); fprintf(stderr,\"runtime error: out of memory\\n\"); exit(1);} swan_rc_slots=np; swan_rc_cap=nc;} int64_t id=swan_rc_next_id++; swan_rc_slots[swan_rc_n].id=id; swan_rc_slots[swan_rc_n].count=1; swan_rc_slots[swan_rc_n].val=v; swan_rc_slots[swan_rc_n].alive=1; swan_rc_n++; return id;}\n\
             static int64_t swan_rc_clone(int64_t h){ swan_rc_slot_t*s=swan_rc_find(h); if(!s) swan_rc_fail(); s->count++; return h;}\n\
             static int64_t swan_rc_get(int64_t h){ swan_rc_slot_t*s=swan_rc_find(h); if(!s) swan_rc_fail(); return s->val;}\n\
             static int64_t swan_rc_count(int64_t h){ swan_rc_slot_t*s=swan_rc_find(h); if(!s) swan_rc_fail(); return s->count;}\n\
             static void swan_rc_drop(int64_t h){ swan_rc_slot_t*s=swan_rc_find(h); if(!s) swan_rc_fail(); if(--s->count<=0) s->alive=0;}\n\
             typedef struct {\n\
                 int64_t val;\n\
             #ifdef _WIN32\n\
                 CRITICAL_SECTION cs;\n\
             #else\n\
                 pthread_mutex_t mu;\n\
             #endif\n\
             } swan_mutex_t;\n\
             static inline int64_t swan_mutex_new(int64_t v) {\n\
                 swan_mutex_t* m = (swan_mutex_t*)malloc(sizeof(swan_mutex_t)); if(!m){ fflush(stdout); fprintf(stderr,\"runtime error: out of memory\\n\"); exit(1);} m->val = v;\n\
             #ifdef _WIN32\n\
                 InitializeCriticalSection(&m->cs);\n\
             #else\n\
                 pthread_mutex_init(&m->mu, NULL);\n\
             #endif\n\
                 return (int64_t)(intptr_t)m;\n\
             }\n\
             static inline swan_mutex_t* swan_mutex_check(int64_t h){ swan_mutex_t* m=(swan_mutex_t*)(intptr_t)h; if(!m){ fflush(stdout); fprintf(stderr,\"runtime error: invalid mutex handle\\n\"); exit(1);} return m;}\n\
             static inline int64_t swan_mutex_lock_get(int64_t h) {\n\
                 swan_mutex_t* m = swan_mutex_check(h);\n\
             #ifdef _WIN32\n\
                 EnterCriticalSection(&m->cs);\n\
             #else\n\
                 pthread_mutex_lock(&m->mu);\n\
             #endif\n\
                 return m->val;\n\
             }\n\
             static inline void swan_mutex_set_unlock(int64_t h, int64_t v) {\n\
                 swan_mutex_t* m = swan_mutex_check(h);\n\
                 m->val = v;\n\
             #ifdef _WIN32\n\
                 LeaveCriticalSection(&m->cs);\n\
             #else\n\
                 pthread_mutex_unlock(&m->mu);\n\
             #endif\n\
             }\n\
             typedef struct {\n\
                 int64_t* data; size_t head; size_t len; size_t cap;\n\
             #ifdef _WIN32\n\
                 CRITICAL_SECTION cs; CONDITION_VARIABLE cv;\n\
             #else\n\
                 pthread_mutex_t mu; pthread_cond_t cv;\n\
             #endif\n\
             } swan_chan_t;\n\
             static inline int64_t swan_chan_new(void) {\n\
                 swan_chan_t* c = (swan_chan_t*)calloc(1, sizeof(swan_chan_t));\n\
             #ifdef _WIN32\n\
                 InitializeCriticalSection(&c->cs); InitializeConditionVariable(&c->cv);\n\
             #else\n\
                 pthread_mutex_init(&c->mu, NULL); pthread_cond_init(&c->cv, NULL);\n\
             #endif\n\
                 return (int64_t)(intptr_t)c;\n\
             }\n\
             static inline void swan_chan_send(int64_t h, int64_t v) {\n\
                 swan_chan_t* c = (swan_chan_t*)(intptr_t)h;\n\
             #ifdef _WIN32\n\
                 EnterCriticalSection(&c->cs);\n\
             #else\n\
                 pthread_mutex_lock(&c->mu);\n\
             #endif\n\
                 if (c->len == c->cap) {\n\
                     size_t ncap = c->cap ? c->cap * 2 : 8;\n\
                     int64_t* nd = (int64_t*)malloc(ncap * sizeof(int64_t));\n\
                     for (size_t i = 0; i < c->len; i++) nd[i] = c->data[(c->head + i) % c->cap];\n\
                     free(c->data); c->data = nd; c->head = 0; c->cap = ncap;\n\
                 }\n\
                 c->data[(c->head + c->len) % c->cap] = v; c->len++;\n\
             #ifdef _WIN32\n\
                 WakeConditionVariable(&c->cv); LeaveCriticalSection(&c->cs);\n\
             #else\n\
                 pthread_cond_signal(&c->cv); pthread_mutex_unlock(&c->mu);\n\
             #endif\n\
             }\n\
             static inline int64_t swan_chan_recv(int64_t h) {\n\
                 swan_chan_t* c = (swan_chan_t*)(intptr_t)h;\n\
             #ifdef _WIN32\n\
                 EnterCriticalSection(&c->cs);\n\
                 while (c->len == 0) SleepConditionVariableCS(&c->cv, &c->cs, INFINITE);\n\
                 int64_t v = c->data[c->head]; c->head = (c->head + 1) % c->cap; c->len--;\n\
                 LeaveCriticalSection(&c->cs);\n\
             #else\n\
                 pthread_mutex_lock(&c->mu);\n\
                 while (c->len == 0) pthread_cond_wait(&c->cv, &c->mu);\n\
                 int64_t v = c->data[c->head]; c->head = (c->head + 1) % c->cap; c->len--;\n\
                 pthread_mutex_unlock(&c->mu);\n\
             #endif\n\
                 return v;\n\
             }\n\
             typedef struct { const char* key; int64_t val; } swan_map_entry_t;\n\
             typedef struct { size_t len; size_t cap; swan_map_entry_t* items; } swan_map_t;\n\
             static inline int64_t swan_map_new(void) { swan_map_t* m = (swan_map_t*)calloc(1, sizeof(swan_map_t)); return (int64_t)(intptr_t)m; }\n\
             static inline void swan_map_set(int64_t h, const char* k, int64_t v) {\n\
                 swan_map_t* m = (swan_map_t*)(intptr_t)h;\n\
                 for (size_t i = 0; i < m->len; i++) { if (strcmp(m->items[i].key, k) == 0) { m->items[i].val = v; return; } }\n\
                 if (m->len >= m->cap) { m->cap = m->cap ? m->cap * 2 : 8; m->items = (swan_map_entry_t*)realloc(m->items, m->cap * sizeof(swan_map_entry_t)); }\n\
                 size_t kl = strlen(k) + 1; char* kc = (char*)malloc(kl); memcpy(kc, k, kl);\n\
                 m->items[m->len++] = (swan_map_entry_t){ kc, v };\n\
             }\n\
             static inline bool swan_map_try_get(int64_t h, const char* k, int64_t* out) {\n\
                 swan_map_t* m = (swan_map_t*)(intptr_t)h;\n\
                 for (size_t i = 0; i < m->len; i++) { if (strcmp(m->items[i].key, k) == 0) { *out = m->items[i].val; return true; } }\n\
                 return false;\n\
             }\n\
             static inline bool swan_map_has(int64_t h, const char* k) { int64_t d; return swan_map_try_get(h, k, &d); }\n\
             static inline bool swan_map_remove(int64_t h, const char* k) {\n\
                 swan_map_t* m = (swan_map_t*)(intptr_t)h;\n\
                 for (size_t i = 0; i < m->len; i++) { if (strcmp(m->items[i].key, k) == 0) { m->items[i] = m->items[--m->len]; return true; } }\n\
                 return false;\n\
             }\n\
             static inline int64_t swan_map_len(int64_t h) { swan_map_t* m = (swan_map_t*)(intptr_t)h; return (int64_t)m->len; }\n\
             static int swan_cmp_cstr(const void* a, const void* b) { return strcmp(*(const char* const*)a, *(const char* const*)b); }\n\
             static inline const char* swan_str_cat(const char* a, const char* b) {\n\
                 size_t la = strlen(a), lb = strlen(b);\n\
                 char* out = (char*)malloc(la + lb + 1);\n\
                 memcpy(out, a, la); memcpy(out + la, b, lb); out[la + lb] = '\\0';\n\
                 return out;\n\
             }\n\n\
             typedef struct { char _u; } swan_unit_t;\n\
             static inline void swan_net_init(void) {\n\
             #ifdef _WIN32\n\
                 static int inited = 0; if (!inited) { WSADATA wsa; WSAStartup(MAKEWORD(2, 2), &wsa); inited = 1; }\n\
             #endif\n\
             }\n\
             static inline int64_t swan_tcp_connect(const char* host, int64_t port) {\n\
                 swan_net_init();\n\
                 char pbuf[16]; snprintf(pbuf, sizeof(pbuf), \"%lld\", (long long)port);\n\
                 struct addrinfo hints = {0}, *res = NULL;\n\
                 hints.ai_family = AF_UNSPEC; hints.ai_socktype = SOCK_STREAM;\n\
                 if (getaddrinfo(host, pbuf, &hints, &res) != 0 || !res) return -1;\n\
                 intptr_t fd = (intptr_t)socket(res->ai_family, res->ai_socktype, res->ai_protocol);\n\
                 if (fd < 0 || connect((int)fd, res->ai_addr, (int)res->ai_addrlen) != 0) {\n\
                     if (fd >= 0) {\n\
             #ifdef _WIN32\n\
                         closesocket((SOCKET)fd);\n\
             #else\n\
                         close((int)fd);\n\
             #endif\n\
                     }\n\
                     freeaddrinfo(res); return -1;\n\
                 }\n\
                 freeaddrinfo(res); return (int64_t)fd;\n\
             }\n\
             static inline int64_t swan_tcp_write(int64_t fd, const char* data) {\n\
             #ifdef _WIN32\n\
                 return (int64_t)send((SOCKET)fd, data, (int)strlen(data), 0);\n\
             #else\n\
                 return (int64_t)send((int)fd, data, strlen(data), 0);\n\
             #endif\n\
             }\n\
             static inline const char* swan_tcp_read(int64_t fd, int64_t maxb) {\n\
                 if (maxb <= 0) { char* b = (char*)malloc(1); b[0] = '\\0'; return b; }\n\
                 char* b = (char*)malloc((size_t)maxb + 1);\n\
             #ifdef _WIN32\n\
                 int n = recv((SOCKET)fd, b, (int)maxb, 0);\n\
             #else\n\
                 ssize_t n = recv((int)fd, b, (size_t)maxb, 0);\n\
             #endif\n\
                 if (n < 0) { free(b); return NULL; }\n\
                 b[n] = '\\0'; return b;\n\
             }\n\
             static inline int64_t swan_tcp_listen(const char* host, int64_t port) {\n\
                 swan_net_init();\n\
                 char pbuf[16]; snprintf(pbuf, sizeof(pbuf), \"%lld\", (long long)port);\n\
                 struct addrinfo hints = {0}, *res = NULL;\n\
                 hints.ai_family = AF_UNSPEC; hints.ai_socktype = SOCK_STREAM; hints.ai_flags = AI_PASSIVE;\n\
                 if (getaddrinfo(host, pbuf, &hints, &res) != 0 || !res) return -1;\n\
                 intptr_t fd = (intptr_t)socket(res->ai_family, res->ai_socktype, res->ai_protocol);\n\
                 int opt = 1;\n\
             #ifdef _WIN32\n\
                 setsockopt((SOCKET)fd, SOL_SOCKET, SO_REUSEADDR, (const char*)&opt, sizeof(opt));\n\
                 if (fd < 0 || bind((SOCKET)fd, res->ai_addr, (int)res->ai_addrlen) != 0 || listen((SOCKET)fd, 16) != 0) {\n\
                     if (fd >= 0) closesocket((SOCKET)fd);\n\
                     freeaddrinfo(res); return -1;\n\
                 }\n\
             #else\n\
                 setsockopt((int)fd, SOL_SOCKET, SO_REUSEADDR, &opt, sizeof(opt));\n\
                 if (fd < 0 || bind((int)fd, res->ai_addr, res->ai_addrlen) != 0 || listen((int)fd, 16) != 0) {\n\
                     if (fd >= 0) close((int)fd);\n\
                     freeaddrinfo(res); return -1;\n\
                 }\n\
             #endif\n\
                 freeaddrinfo(res); return (int64_t)fd;\n\
             }\n\
             static inline int64_t swan_tcp_accept(int64_t fd) {\n\
             #ifdef _WIN32\n\
                 SOCKET c = accept((SOCKET)fd, NULL, NULL);\n\
                 return (c == INVALID_SOCKET) ? -1 : (int64_t)c;\n\
             #else\n\
                 int c = accept((int)fd, NULL, NULL);\n\
                 return (c < 0) ? -1 : (int64_t)c;\n\
             #endif\n\
             }\n\
             static inline void swan_tcp_close(int64_t fd) {\n\
             #ifdef _WIN32\n\
                 closesocket((SOCKET)fd);\n\
             #else\n\
                 close((int)fd);\n\
             #endif\n\
             }\n\
             static const swan_unit_t SWAN_UNIT = {0};\n\
             typedef struct { int64_t start; int64_t end; bool inclusive; } swan_range_t;\n\n\
             static inline int64_t swan_div_i64(int64_t a, int64_t b) {\n\
                 if (b == 0) { fflush(stdout); fprintf(stderr, \"runtime error: division by zero\\n\"); exit(1); }\n\
                 if (a == INT64_MIN && b == -1) { fflush(stdout); fprintf(stderr, \"runtime error: integer overflow in division\\n\"); exit(1); }\n\
                 return a / b;\n\
             }\n\
             static inline int64_t swan_rem_i64(int64_t a, int64_t b) {\n\
                 if (b == 0) { fflush(stdout); fprintf(stderr, \"runtime error: remainder by zero\\n\"); exit(1); }\n\
                 if (a == INT64_MIN && b == -1) { fflush(stdout); fprintf(stderr, \"runtime error: integer overflow in remainder\\n\"); exit(1); }\n\
                 return a % b;\n\
             }\n\
             static inline int64_t swan_add_i64(int64_t a, int64_t b) {\n\
                 if ((b > 0 && a > INT64_MAX - b) || (b < 0 && a < INT64_MIN - b)) { fflush(stdout); fprintf(stderr, \"runtime error: integer overflow in addition\\n\"); exit(1); }\n\
                 return a + b;\n\
             }\n\
             static inline int64_t swan_sub_i64(int64_t a, int64_t b) {\n\
                 if ((b < 0 && a > INT64_MAX + b) || (b > 0 && a < INT64_MIN + b)) { fflush(stdout); fprintf(stderr, \"runtime error: integer overflow in subtraction\\n\"); exit(1); }\n\
                 return a - b;\n\
             }\n\
             static inline int64_t swan_mul_i64(int64_t a, int64_t b) {\n\
             #ifdef __SIZEOF_INT128__\n\
                 __int128 r = (__int128)a * (__int128)b;\n\
                 if (r > (__int128)INT64_MAX || r < (__int128)INT64_MIN) { fflush(stdout); fprintf(stderr, \"runtime error: integer overflow in multiplication\\n\"); exit(1); }\n\
                 return (int64_t)r;\n\
             #else\n\
                 { int64_t r = a * b; if (a != 0 && r / a != b) { fflush(stdout); fprintf(stderr, \"runtime error: integer overflow in multiplication\\n\"); exit(1); } return r; }\n\
             #endif\n\
             }\n\
             static inline int64_t swan_neg_i64(int64_t a) {\n\
                 if (a == INT64_MIN) { fflush(stdout); fprintf(stderr, \"runtime error: integer overflow on negation\\n\"); exit(1); }\n\
                 return -a;\n\
             }\n\
             static inline const char* swan_fmt_int(int64_t v) {\n\
                 char* b = (char*)malloc(32); snprintf(b, 32, \"%\" PRId64, v); return b;\n\
             }\n\
             static inline const char* swan_fmt_float(double v) {\n\
                 char* b = (char*)malloc(64); snprintf(b, 64, \"%g\", v); return b;\n\
             }\n\
             static inline const char* swan_fmt_bool(bool v) { return v ? \"true\" : \"false\"; }\n\
             static inline const char* swan_fmt_char(uint32_t c) {\n\
                 char* b = (char*)malloc(8); b[0] = (char)c; b[1] = '\\0'; return b;\n\
             }\n\
             static inline bool swan_try_parse_int(const char* s, int64_t* out) {\n\
                 while (*s && isspace((unsigned char)*s)) s++;\n\
                 if (*s == '\\0') return false;\n\
                 char* end = NULL;\n\
                 long long v = strtoll(s, &end, 10);\n\
                 if (end == s) return false;\n\
                 while (*end && isspace((unsigned char)*end)) end++;\n\
                 if (*end != '\\0') return false;\n\
                 *out = (int64_t)v; return true;\n\
             }\n\
             static inline bool swan_try_parse_float(const char* s, double* out) {\n\
                 while (*s && isspace((unsigned char)*s)) s++;\n\
                 if (*s == '\\0') return false;\n\
                 char* end = NULL;\n\
                 double v = strtod(s, &end);\n\
                 if (end == s) return false;\n\
                 while (*end && isspace((unsigned char)*end)) end++;\n\
                 if (*end != '\\0') return false;\n\
                 *out = v; return true;\n\
             }\n\
             static inline const char* swan_str_concat(const char* a, const char* b) {\n\
                 size_t la = strlen(a), lb = strlen(b);\n\
                 char* r = (char*)malloc(la + lb + 1);\n\
                 memcpy(r, a, la); memcpy(r + la, b, lb); r[la + lb] = '\\0';\n\
                 return r;\n\
             }\n\
             static inline int64_t swan_std_math_abs(int64_t x) { if (x == INT64_MIN) { fflush(stdout); fprintf(stderr, \"runtime error: integer overflow in std.math.abs\\n\"); exit(1); } return x < 0 ? -x : x; }\n\
             static inline int64_t swan_std_math_min(int64_t a, int64_t b) { return a < b ? a : b; }\n\
             static inline int64_t swan_std_math_max(int64_t a, int64_t b) { return a > b ? a : b; }\n\
             static inline int64_t swan_std_math_clamp(int64_t x, int64_t lo, int64_t hi) { return x < lo ? lo : (x > hi ? hi : x); }\n\
             static uint64_t swan_rng_state = 0;\n\
             static inline int64_t swan_std_math_rand_int(int64_t lo, int64_t hi) {\n\
                 if (hi < lo) { int64_t t = lo; lo = hi; hi = t; }\n\
                 if (swan_rng_state == 0) {\n\
                     swan_rng_state = (uint64_t)swan_std_time_now_ms() ^ 0x9e3779b97f4a7c15ULL;\n\
                     if (swan_rng_state == 0) swan_rng_state = 88172645463325252ULL;\n\
                 }\n\
                 uint64_t x = swan_rng_state;\n\
                 x ^= x << 13; x ^= x >> 7; x ^= x << 17;\n\
                 swan_rng_state = x;\n\
                 uint64_t span = (uint64_t)(hi - lo) + 1ULL;\n\
                 return lo + (int64_t)(x % span);\n\
             }\n\
             static inline const char* swan_std_strings_trim(const char* s) {\n\
                 while (*s && isspace((unsigned char)*s)) s++;\n\
                 size_t len = strlen(s);\n\
                 while (len > 0 && isspace((unsigned char)s[len - 1])) len--;\n\
                 char* out = (char*)malloc(len + 1);\n\
                 memcpy(out, s, len); out[len] = '\\0'; return out;\n\
             }\n\
             static inline const char* swan_std_strings_to_upper(const char* s) {\n\
                 size_t len = strlen(s); char* out = (char*)malloc(len + 1);\n\
                 for (size_t i = 0; i < len; i++) out[i] = (char)toupper((unsigned char)s[i]);\n\
                 out[len] = '\\0'; return out;\n\
             }\n\
             static inline const char* swan_std_strings_to_lower(const char* s) {\n\
                 size_t len = strlen(s); char* out = (char*)malloc(len + 1);\n\
                 for (size_t i = 0; i < len; i++) out[i] = (char)tolower((unsigned char)s[i]);\n\
                 out[len] = '\\0'; return out;\n\
             }\n\
             static inline bool swan_std_strings_contains(const char* s, const char* sub) { return strstr(s, sub) != NULL; }\n\
             static inline bool swan_std_strings_starts_with(const char* s, const char* p) {\n\
                 size_t lp = strlen(p); return strncmp(s, p, lp) == 0;\n\
             }\n\
             static inline bool swan_std_strings_ends_with(const char* s, const char* p) {\n\
                 size_t ls = strlen(s), lp = strlen(p); return lp <= ls && strcmp(s + ls - lp, p) == 0;\n\
             }\n\
             static inline const char* swan_std_strings_replace(const char* s, const char* from, const char* to) {\n\
                 size_t lf = strlen(from), lt = strlen(to);\n\
                 if (lf == 0) return s;\n\
                 const char* cur = s; size_t count = 0;\n\
                 while ((cur = strstr(cur, from)) != NULL) { count++; cur += lf; }\n\
                 size_t out_len = strlen(s) + count * (lt - lf);\n\
                 char* out = (char*)malloc(out_len + 1); char* dst = out; cur = s;\n\
                 const char* hit;\n\
                 while ((hit = strstr(cur, from)) != NULL) {\n\
                     size_t seg = (size_t)(hit - cur); memcpy(dst, cur, seg); dst += seg;\n\
                     memcpy(dst, to, lt); dst += lt; cur = hit + lf;\n\
                 }\n\
                 strcpy(dst, cur); return out;\n\
             }\n\
             static inline const char* swan_std_io_read_line(void) {\n\
                 char* buf = (char*)malloc(4096);\n\
                 if (!fgets(buf, 4096, stdin)) { buf[0] = '\\0'; return buf; }\n\
                 size_t len = strlen(buf);\n\
                 while (len > 0 && (buf[len - 1] == '\\n' || buf[len - 1] == '\\r')) buf[--len] = '\\0';\n\
                 return buf;\n\
             }\n\
             static inline swan_unit_t swan_std_io_eprint(const char* s) { fprintf(stderr, \"%s\\n\", s); return SWAN_UNIT; }\n\
             static inline swan_unit_t swan_std_io_write(const char* s) { fputs(s, stdout); fflush(stdout); return SWAN_UNIT; }\n\
             static inline const char* swan_std_io_input(const char* p) { fputs(p, stdout); fflush(stdout); return swan_std_io_read_line(); }\n\
             static inline int64_t swan_std_io_input_int(const char* p) {\n\
                 for (;;) {\n\
                     fputs(p, stdout); fflush(stdout);\n\
                     const char* ln = swan_std_io_read_line();\n\
                     if (feof(stdin) && ln[0] == '\\0') return 0;\n\
                     int64_t v = 0;\n\
                     if (swan_try_parse_int(ln, &v)) return v;\n\
                     puts(\"Please enter a valid integer.\");\n\
                 }\n\
             }\n\
             static inline double swan_std_io_input_float(const char* p) {\n\
                 for (;;) {\n\
                     fputs(p, stdout); fflush(stdout);\n\
                     const char* ln = swan_std_io_read_line();\n\
                     if (feof(stdin) && ln[0] == '\\0') return 0.0;\n\
                     double v = 0.0;\n\
                     if (swan_try_parse_float(ln, &v)) return v;\n\
                     puts(\"Please enter a valid number.\");\n\
                 }\n\
             }\n\
             static inline bool swan_std_fs_exists(const char* p) { FILE* f = fopen(p, \"rb\"); if (f) { fclose(f); return true; } return false; }\n\n",
        );

        // Register function ASTs and emit non-generic user structs and enums
        for item in &program.items {
            match item {
                Item::Struct(s) => self.emit_struct_def(s),
                Item::Enum(e) => self.emit_enum_def(e),
                Item::Function(f) => {
                    self.fn_asts.insert(self.resolution.node_to_def[&f.id], f);
                }
                Item::Impl(imp) => {
                    for m in &imp.methods {
                        self.fn_asts.insert(self.resolution.node_to_def[&m.id], m);
                    }
                }
                Item::Trait(_) => {}
                Item::Import(imp) => {
                    for sub in &imp.items {
                        match sub {
                            Item::Struct(s) => self.emit_struct_def(s),
                            Item::Enum(e) => self.emit_enum_def(e),
                            Item::Function(f) => {
                                self.fn_asts.insert(self.resolution.node_to_def[&f.id], f);
                            }
                            Item::Impl(im) => {
                                for m in &im.methods {
                                    self.fn_asts.insert(self.resolution.node_to_def[&m.id], m);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        // Register nested function declarations (emitted as ordinary C functions)
        let mut nested_fns: Vec<&FnDecl> = Vec::new();
        for f in self.fn_asts.values().copied().collect::<Vec<_>>() {
            let mut nested = Vec::new();
            crate::ast::collect_nested_fns(&f.body, &mut nested);
            for decl in nested {
                if let Some(&def_id) = self.resolution.node_to_def.get(&decl.id) {
                    self.fn_asts.insert(def_id, decl);
                    nested_fns.push(decl);
                }
            }
        }

        // Emit non-generic function prototypes and bodies (generic ones are monomorphized on demand)
        for item in &program.items {
            match item {
                Item::Function(f) => {
                    if f.generic_params.is_empty() {
                        self.emit_fn(f, None)?;
                    }
                }
                Item::Impl(imp) => {
                    let target_def = self.resolution.node_to_def[&imp.id];
                    let target_is_generic = !self
                        .tc
                        .generic_params
                        .get(&target_def)
                        .map(|g| g.is_empty())
                        .unwrap_or(true);
                    if !target_is_generic {
                        for m in &imp.methods {
                            if m.generic_params.is_empty() {
                                self.emit_fn(m, Some(target_def))?;
                            }
                        }
                    }
                }
                Item::Import(imp) => {
                    for sub in &imp.items {
                        if let Item::Function(f) = sub
                            && f.generic_params.is_empty()
                        {
                            self.emit_fn(f, None)?;
                        }
                    }
                }
                _ => {}
            }
        }

        for decl in &nested_fns {
            if decl.generic_params.is_empty() {
                self.emit_fn(decl, None)?;
            }
        }

        self.out.push_str(&self.type_defs);
        self.out.push('\n');
        self.out.push_str(&self.fn_decls);
        self.out.push('\n');
        self.out.push_str(&self.fn_defs);

        if let Some(&main_def) = self.resolution.functions_by_name.get(&self.main_sym) {
            let _ = writeln!(
                self.out,
                "\nint main(int argc, char** argv) {{\n    swan_argc = argc;\n    swan_argv = argv;\n#ifdef _WIN32\n    _setmode(_fileno(stdout), _O_BINARY);\n    _setmode(_fileno(stdin), _O_BINARY);\n#endif\n    {}();\n    return 0;\n}}",
                self.fn_c_name(main_def)
            );
        }

        Ok(())
    }

    fn emit_struct_def(&mut self, s: &StructDecl) {
        if !s.generic_params.is_empty() {
            return;
        }
        let def_id = self.resolution.node_to_def[&s.id];
        let cname = format!("swan_struct_{}", def_id.0);
        if !self.emitted_types.insert(cname.clone()) {
            return;
        }
        let fields = self
            .tc
            .struct_fields
            .get(&def_id)
            .cloned()
            .unwrap_or_default();
        let mut fstr = String::new();
        if fields.is_empty() {
            fstr.push_str("char _empty; ");
        } else {
            for (fname, fty) in fields {
                let fc = self.c_type(fty);
                let _ = write!(fstr, "{} {}; ", fc, self.sym(fname));
            }
        }
        let _ = writeln!(self.type_defs, "typedef struct {{ {}}} {};", fstr, cname);
    }

    fn emit_enum_def(&mut self, e: &EnumDecl) {
        if !e.generic_params.is_empty() {
            return;
        }
        let def_id = self.resolution.node_to_def[&e.id];
        let cname = format!("swan_enum_{}", def_id.0);
        if !self.emitted_types.insert(cname.clone()) {
            return;
        }
        let variants = self
            .tc
            .enum_variants
            .get(&def_id)
            .cloned()
            .unwrap_or_default();
        let mut union_fields = String::from("int _dummy;");
        for (vidx, (_vname, _vdef, ftys)) in variants.iter().enumerate() {
            if !ftys.is_empty() {
                let mut inner = String::new();
                for (fidx, fty) in ftys.iter().enumerate() {
                    let fc = self.c_type(*fty);
                    let _ = write!(inner, "{} f{}; ", fc, fidx);
                }
                let _ = write!(union_fields, " struct {{ {}}} v{};", inner, vidx);
            }
        }
        let _ = writeln!(
            self.type_defs,
            "typedef struct {{ int tag; union {{ {} }} data; }} {};",
            union_fields, cname
        );
    }

    fn emit_fn(&mut self, f: &FnDecl, _self_type: Option<DefId>) -> Result<(), String> {
        let fn_def = self.resolution.node_to_def[&f.id];
        let cname = self.fn_c_name(fn_def);
        self.emit_fn_named(f, &cname)
    }

    fn emit_fn_named(&mut self, f: &FnDecl, cname: &str) -> Result<(), String> {
        let fn_def = self.resolution.node_to_def[&f.id];
        let fn_ty = self.tc.def_types[&fn_def];
        let Type::Function { params: ptys, ret } = self.tc.types.get(fn_ty).clone() else {
            return Ok(());
        };
        let ret_c = self.c_type(ret);

        let mut sig_params = Vec::new();
        self.mut_params.clear();
        for (p, pty) in f.params.iter().zip(ptys.iter()) {
            let pdef = self.resolution.node_to_def[&p.id];
            let pc = self.c_type(*pty);
            if p.mode == ParamMode::Mut {
                self.mut_params.insert(pdef);
                sig_params.push(format!("{}* {}", pc, self.var_c_name(pdef)));
            } else {
                sig_params.push(format!("{} {}", pc, self.var_c_name(pdef)));
            }
        }
        let sig = format!(
            "static {} {}({})",
            ret_c,
            cname,
            if sig_params.is_empty() {
                "void".to_owned()
            } else {
                sig_params.join(", ")
            }
        );
        let _ = writeln!(self.fn_decls, "{};", sig);

        let mut body_out = String::new();
        let _ = writeln!(body_out, "{} {{", sig);
        let prev_ret_c = std::mem::replace(&mut self.current_ret_c, ret_c.clone());
        let tail_expr = self.emit_block(&f.body, &mut body_out, 1)?;
        self.current_ret_c = prev_ret_c;
        let resolved_ret = self.resolve_ty_id(ret);
        if resolved_ret != self.tc.types.unit && resolved_ret != self.tc.types.never {
            if let Some(val) = tail_expr {
                let _ = writeln!(body_out, "    return {};", val);
            }
        } else {
            if let Some(val) = tail_expr {
                let _ = writeln!(body_out, "    (void)({});", val);
            }
            let _ = writeln!(body_out, "    return SWAN_UNIT;");
        }
        let _ = writeln!(body_out, "}}");
        self.fn_defs.push_str(&body_out);
        Ok(())
    }

    fn indent_str(depth: usize) -> String {
        "    ".repeat(depth)
    }

    fn emit_block(
        &mut self,
        block: &Block,
        out: &mut String,
        depth: usize,
    ) -> Result<Option<String>, String> {
        let mut drop_vars: Vec<(DefId, DefId)> = Vec::new();
        for stmt in &block.stmts {
            self.emit_stmt(stmt, out, depth)?;
            if let Stmt::VarDecl { id, .. } = stmt {
                let var_def = self.resolution.node_to_def[id];
                let ty = self.tc.def_types[&var_def];
                if let Type::Struct(sdef) | Type::Applied { base: sdef, .. } =
                    self.effective_type(ty)
                    && let Some(&drop_def) = self.resolution.drop_impls.get(&sdef)
                {
                    drop_vars.push((var_def, drop_def));
                }
            }
        }
        let ind = Self::indent_str(depth);
        if let Some(tail) = &block.tail {
            let val = self.emit_expr(tail, out, depth)?;
            if !drop_vars.is_empty() {
                let rty = self.tc.node_types[&tail.id];
                let resolved_rty = self.resolve_ty_id(rty);
                if resolved_rty != self.tc.types.unit && resolved_rty != self.tc.types.never {
                    let cty = self.c_type(rty);
                    let tmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, cty, tmp, val);
                    self.emit_drops(&drop_vars, out, depth);
                    return Ok(Some(tmp));
                }
            }
            self.emit_drops(&drop_vars, out, depth);
            Ok(Some(val))
        } else {
            self.emit_drops(&drop_vars, out, depth);
            Ok(None)
        }
    }

    fn emit_drops(&self, drop_vars: &[(DefId, DefId)], out: &mut String, depth: usize) {
        let ind = Self::indent_str(depth);
        for &(var_def, drop_def) in drop_vars.iter().rev() {
            let is_mut = self
                .resolution
                .fn_param_modes
                .get(&drop_def)
                .and_then(|m| m.first())
                .is_some_and(|m| *m == ParamMode::Mut);
            if is_mut {
                let _ = writeln!(
                    out,
                    "{}{}(&{});",
                    ind,
                    self.fn_c_name(drop_def),
                    self.var_c_name(var_def)
                );
            } else {
                let _ = writeln!(
                    out,
                    "{}{}({});",
                    ind,
                    self.fn_c_name(drop_def),
                    self.var_c_name(var_def)
                );
            }
        }
    }

    fn emit_stmt(&mut self, stmt: &Stmt, out: &mut String, depth: usize) -> Result<(), String> {
        let ind = Self::indent_str(depth);
        match stmt {
            Stmt::VarDecl { id, init, .. } => {
                let def_id = self.resolution.node_to_def[id];
                let ty = self.tc.def_types[&def_id];
                let cty = self.c_type(ty);
                let val = self.emit_expr(init, out, depth)?;
                let _ = writeln!(out, "{}{} {} = {};", ind, cty, self.var_c_name(def_id), val);
            }
            Stmt::TupleDecl { bindings, init, .. } => {
                let init_ty = self.tc.node_types[&init.id];
                let init_cty = self.c_type(init_ty);
                let val = self.emit_expr(init, out, depth)?;
                let tup_tmp = self.next_tmp();
                let _ = writeln!(out, "{}{} {} = {};", ind, init_cty, tup_tmp, val);
                for (idx, b) in bindings.iter().enumerate() {
                    let bdef = self.resolution.node_to_def[&b.id];
                    let bty = self.tc.def_types[&bdef];
                    let bcty = self.c_type(bty);
                    let _ = writeln!(
                        out,
                        "{}{} {} = {}.f{};",
                        ind,
                        bcty,
                        self.var_c_name(bdef),
                        tup_tmp,
                        idx
                    );
                }
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    let val = self.emit_expr(v, out, depth)?;
                    let _ = writeln!(out, "{}return {};", ind, val);
                } else {
                    let _ = writeln!(out, "{}return SWAN_UNIT;", ind);
                }
            }
            Stmt::Break { .. } => {
                let _ = writeln!(out, "{}break;", ind);
            }
            Stmt::Continue { .. } => {
                let _ = writeln!(out, "{}continue;", ind);
            }
            Stmt::While { cond, body, .. } => {
                let _ = writeln!(out, "{}while (1) {{", ind);
                let c = self.emit_expr(cond, out, depth + 1)?;
                let _ = writeln!(out, "{}    if (!({})) break;", ind, c);
                self.emit_block(body, out, depth + 1)?;
                let _ = writeln!(out, "{}}}", ind);
            }
            Stmt::Loop { body, .. } => {
                let _ = writeln!(out, "{}while (1) {{", ind);
                self.emit_block(body, out, depth + 1)?;
                let _ = writeln!(out, "{}}}", ind);
            }
            Stmt::For {
                var_id, iter, body, ..
            } => {
                let vdef = self.resolution.node_to_def[var_id];
                let vname = self.var_c_name(vdef);
                let iter_ty = self.tc.node_types[&iter.id];
                let iter_val = self.emit_expr(iter, out, depth)?;
                match self.tc.types.get(iter_ty).clone() {
                    Type::Range => {
                        let rtmp = self.next_tmp();
                        let _ = writeln!(out, "{}swan_range_t {} = {};", ind, rtmp, iter_val);
                        let cmp = format!(
                            "{}.inclusive ? ({} <= {}.end) : ({} < {}.end)",
                            rtmp, vname, rtmp, vname, rtmp
                        );
                        let _ = writeln!(
                            out,
                            "{}for (int64_t {} = {}.start; {}; {}++) {{",
                            ind, vname, rtmp, cmp, vname
                        );
                        self.emit_block(body, out, depth + 1)?;
                        let _ = writeln!(out, "{}}}", ind);
                    }
                    Type::Array(elem_ty) => {
                        let atmp = self.next_tmp();
                        let itmp = self.next_tmp();
                        let acty = self.c_type(iter_ty);
                        let ecty = self.c_type(elem_ty);
                        let _ = writeln!(out, "{}{} {} = {};", ind, acty, atmp, iter_val);
                        let _ = writeln!(
                            out,
                            "{}for (int64_t {} = 0; {} < {}.len; {}++) {{",
                            ind, itmp, itmp, atmp, itmp
                        );
                        let _ = writeln!(
                            out,
                            "{}    {} {} = {}.data[{}];",
                            ind, ecty, vname, atmp, itmp
                        );
                        self.emit_block(body, out, depth + 1)?;
                        let _ = writeln!(out, "{}}}", ind);
                    }
                    Type::Set(elem_ty) => {
                        let stmp = self.next_tmp();
                        let itmp = self.next_tmp();
                        let scty = self.c_type(iter_ty);
                        let ecty = self.c_type(elem_ty);
                        let _ = writeln!(out, "{}{} {} = {};", ind, scty, stmp, iter_val);
                        let _ = writeln!(
                            out,
                            "{}for (size_t {} = 0; {} < {}.len; {}++) {{",
                            ind, itmp, itmp, stmp, itmp
                        );
                        let _ = writeln!(
                            out,
                            "{}    {} {} = {}.items[{}];",
                            ind, ecty, vname, stmp, itmp
                        );
                        self.emit_block(body, out, depth + 1)?;
                        let _ = writeln!(out, "{}}}", ind);
                    }
                    _ => {}
                }
            }
            Stmt::Expr { expr, .. } => {
                let val = self.emit_expr(expr, out, depth)?;
                let _ = writeln!(out, "{}(void)({});", ind, val);
            }
            Stmt::FnDecl { .. } => {}
        }
        Ok(())
    }

    fn emit_expr(&mut self, expr: &Expr, out: &mut String, depth: usize) -> Result<String, String> {
        let ind = Self::indent_str(depth);
        match &expr.kind {
            ExprKind::Literal(lit) => Ok(match lit {
                Literal::Int(v) => format!("((int64_t){}LL)", v),
                Literal::Float(v) => format!("((double){:?})", v),
                Literal::Bool(b) => if *b { "true" } else { "false" }.to_owned(),
                Literal::Char(c) => format!("((uint32_t){})", *c as u32),
                Literal::String(s) => c_string_lit(s),
                Literal::Unit => "SWAN_UNIT".to_owned(),
            }),
            ExprKind::Var(_) => {
                let def_id = self.resolution.node_to_def[&expr.id];
                let info = self.resolution.def(def_id);
                if info.kind == DefKind::EnumVariant
                    && let Some(&(enum_def, _)) = self.resolution.prelude_variants.get(&info.name)
                {
                    let ty = self.tc.node_types[&expr.id];
                    let cty = self.c_type(ty);
                    let variants = self.tc.enum_variants[&enum_def].clone();
                    let tag = variants
                        .iter()
                        .position(|(_, vd, _)| *vd == def_id)
                        .unwrap_or(0);
                    let tmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {{ .tag = {} }};", ind, cty, tmp, tag);
                    return Ok(tmp);
                }
                if info.kind == DefKind::Function {
                    let fn_ty = self.tc.node_types[&expr.id];
                    let fnptr_c = self.c_type(fn_ty);
                    if let Type::Function { params: ptys, ret } = self.effective_type(fn_ty) {
                        let mut fn_subst = HashMap::new();
                        if let Some(&gen_ty) = self.tc.def_types.get(&def_id) {
                            self.unify_subst(gen_ty, fn_ty, &mut fn_subst);
                        }
                        let target_fn = self.ensure_mono_fn(def_id, &fn_subst)?;
                        let tid = self.next_tramp();
                        let tname = format!("swan_tramp_{}", tid);
                        let ret_c = self.c_type(ret);
                        let mut sig_params = vec!["void* _env".to_owned()];
                        let mut call_args = Vec::new();
                        for (i, pty) in ptys.iter().enumerate() {
                            let pc = self.c_type(*pty);
                            sig_params.push(format!("{} _p{}", pc, i));
                            call_args.push(format!("_p{}", i));
                        }
                        let sig = format!("static {} {}({})", ret_c, tname, sig_params.join(", "));
                        let _ = writeln!(self.fn_decls, "{};", sig);
                        let _ = writeln!(
                            self.fn_defs,
                            "{} {{ (void)_env; return {}({}); }}",
                            sig,
                            target_fn,
                            call_args.join(", ")
                        );
                        let tmp = self.next_tmp();
                        let _ = writeln!(
                            out,
                            "{}{} {} = {{ .fn = {}, .env = NULL }};",
                            ind, fnptr_c, tmp, tname
                        );
                        return Ok(tmp);
                    }
                }
                if self.mut_params.contains(&def_id) {
                    Ok(format!("(*{})", self.var_c_name(def_id)))
                } else {
                    Ok(self.var_c_name(def_id))
                }
            }
            ExprKind::StringInterp(parts) => {
                let mut cur = c_string_lit("");
                for p in parts {
                    let part_c = match p {
                        InterpPart::Literal(s) => c_string_lit(s),
                        InterpPart::Expr(e) => {
                            let val = self.emit_expr(e, out, depth)?;
                            let ety = self.tc.node_types[&e.id];
                            match self.effective_type(ety) {
                                Type::Int => format!("swan_fmt_int({})", val),
                                Type::Float => format!("swan_fmt_float({})", val),
                                Type::Bool => format!("swan_fmt_bool({})", val),
                                Type::Char => format!("swan_fmt_char({})", val),
                                Type::String => val,
                                Type::Unit => "\"()\"".to_owned(),
                                _ => {
                                    let ph = match self.effective_type(ety) {
                                        Type::Enum(_) => "<enum>",
                                        Type::Struct(_) => "<struct>",
                                        Type::Applied { base, .. } => {
                                            if self.tc.struct_fields.contains_key(&base) {
                                                "<struct>"
                                            } else {
                                                "<enum>"
                                            }
                                        }
                                        Type::Function { .. } => "<function>",
                                        Type::Ref { .. } => "<ref>",
                                        Type::Future(_) => "<future>",
                                        _ => "<value>",
                                    };
                                    format!("\"{}\"", ph)
                                }
                            }
                        }
                    };
                    let tmp = self.next_tmp();
                    let _ = writeln!(
                        out,
                        "{}const char* {} = swan_str_concat({}, {});",
                        ind, tmp, cur, part_c
                    );
                    cur = tmp;
                }
                Ok(cur)
            }
            ExprKind::Unary { op, expr: inner } => match op {
                UnaryOp::Ref | UnaryOp::RefMut => {
                    let lv = self.emit_lvalue(inner, out, depth)?;
                    Ok(format!("(&({}))", lv))
                }
                UnaryOp::Deref => {
                    let v = self.emit_expr(inner, out, depth)?;
                    Ok(format!("(*({}))", v))
                }
                UnaryOp::Neg => {
                    let v = self.emit_expr(inner, out, depth)?;
                    if self.tc.node_types[&inner.id] == self.tc.types.int {
                        Ok(format!("swan_neg_i64({})", v))
                    } else {
                        Ok(format!("(-({}))", v))
                    }
                }
                UnaryOp::Not => {
                    let v = self.emit_expr(inner, out, depth)?;
                    Ok(format!("(!({}))", v))
                }
            },
            ExprKind::Binary { op, lhs, rhs } => {
                let l = self.emit_expr(lhs, out, depth)?;
                let r = self.emit_expr(rhs, out, depth)?;
                let lty = self.tc.node_types[&lhs.id];
                match op {
                    BinaryOp::Range => Ok(format!(
                        "((swan_range_t){{ .start = {}, .end = {}, .inclusive = false }})",
                        l, r
                    )),
                    BinaryOp::RangeInclusive => Ok(format!(
                        "((swan_range_t){{ .start = {}, .end = {}, .inclusive = true }})",
                        l, r
                    )),
                    BinaryOp::Div if lty == self.tc.types.int => {
                        Ok(format!("swan_div_i64({}, {})", l, r))
                    }
                    BinaryOp::Rem => Ok(format!("swan_rem_i64({}, {})", l, r)),
                    BinaryOp::Add if lty == self.tc.types.int => {
                        Ok(format!("swan_add_i64({}, {})", l, r))
                    }
                    BinaryOp::Sub if lty == self.tc.types.int => {
                        Ok(format!("swan_sub_i64({}, {})", l, r))
                    }
                    BinaryOp::Mul if lty == self.tc.types.int => {
                        Ok(format!("swan_mul_i64({}, {})", l, r))
                    }
                    BinaryOp::Add if lty == self.tc.types.string => {
                        Ok(format!("swan_str_cat({}, {})", l, r))
                    }
                    BinaryOp::Eq if lty == self.tc.types.string => {
                        Ok(format!("(strcmp({}, {}) == 0)", l, r))
                    }
                    BinaryOp::Ne if lty == self.tc.types.string => {
                        Ok(format!("(strcmp({}, {}) != 0)", l, r))
                    }
                    _ => {
                        let op_str = match op {
                            BinaryOp::Add => "+",
                            BinaryOp::Sub => "-",
                            BinaryOp::Mul => "*",
                            BinaryOp::Div => "/",
                            BinaryOp::Rem => "%",
                            BinaryOp::Eq => "==",
                            BinaryOp::Ne => "!=",
                            BinaryOp::Lt => "<",
                            BinaryOp::Le => "<=",
                            BinaryOp::Gt => ">",
                            BinaryOp::Ge => ">=",
                            BinaryOp::And => "&&",
                            BinaryOp::Or => "||",
                            BinaryOp::Range | BinaryOp::RangeInclusive => unreachable!(),
                        };
                        Ok(format!("(({}) {} ({}))", l, op_str, r))
                    }
                }
            }
            ExprKind::Assign { op, target, value } => {
                let val = self.emit_expr(value, out, depth)?;
                if let ExprKind::Index { target: arr, index } = &target.kind {
                    let arr_lval = self.emit_lvalue(arr, out, depth)?;
                    let idx_v = self.emit_expr(index, out, depth)?;
                    let _ = writeln!(
                        out,
                        "{}if (({}) < 0 || ({}) >= ({}).len) {{ fprintf(stderr, \"panic: index out of bounds\\n\"); exit(1); }}",
                        ind, idx_v, idx_v, arr_lval
                    );
                    if let Some(helper) = checked_assign_fn(*op)
                        && self.tc.node_types[&target.id] == self.tc.types.int
                    {
                        let _ = writeln!(
                            out,
                            "{}({}).data[{}] = {}(({}).data[{}], {});",
                            ind, arr_lval, idx_v, helper, arr_lval, idx_v, val
                        );
                    } else {
                        let op_str = assign_op_str(*op);
                        let _ = writeln!(
                            out,
                            "{}({}).data[{}] {} {};",
                            ind, arr_lval, idx_v, op_str, val
                        );
                    }
                } else {
                    let lhs = self.emit_lvalue(target, out, depth)?;
                    if let Some(helper) = checked_assign_fn(*op)
                        && self.tc.node_types[&target.id] == self.tc.types.int
                    {
                        let _ = writeln!(out, "{}{} = {}({}, {});", ind, lhs, helper, lhs, val);
                    } else {
                        let op_str = assign_op_str(*op);
                        let _ = writeln!(out, "{}{} {} {};", ind, lhs, op_str, val);
                    }
                }
                Ok("SWAN_UNIT".to_owned())
            }
            ExprKind::ArrayLit(elems) => {
                let arr_ty = self.tc.node_types[&expr.id];
                let cty = self.c_type(arr_ty);
                let tmp = self.next_tmp();
                let _ = writeln!(
                    out,
                    "{}{} {} = {{ .len = 0, .cap = 0, .data = NULL }};",
                    ind, cty, tmp
                );
                for e in elems {
                    let ev = self.emit_expr(e, out, depth)?;
                    let _ = writeln!(out, "{}{}_push(&{}, {});", ind, cty, tmp, ev);
                }
                Ok(tmp)
            }
            ExprKind::TupleLit(elems) => {
                let tup_ty = self.tc.node_types[&expr.id];
                let cty = self.c_type(tup_ty);
                let tmp = self.next_tmp();
                let mut inits = Vec::new();
                for (i, e) in elems.iter().enumerate() {
                    let ev = self.emit_expr(e, out, depth)?;
                    inits.push(format!(".f{} = {}", i, ev));
                }
                let _ = writeln!(out, "{}{} {} = {{ {} }};", ind, cty, tmp, inits.join(", "));
                Ok(tmp)
            }
            ExprKind::MapLit(pairs) => {
                let map_ty = self.tc.node_types[&expr.id];
                let cty = self.c_type(map_ty);
                let tmp = self.next_tmp();
                let _ = writeln!(out, "{}{} {} = {{0}};", ind, cty, tmp);
                for (ke, ve) in pairs {
                    let kv = self.emit_expr(ke, out, depth)?;
                    let vv = self.emit_expr(ve, out, depth)?;
                    let _ = writeln!(out, "{}{}_set(&{}, {}, {});", ind, cty, tmp, kv, vv);
                }
                Ok(tmp)
            }
            ExprKind::SetLit(elems) => {
                let set_ty = self.tc.node_types[&expr.id];
                let cty = self.c_type(set_ty);
                let tmp = self.next_tmp();
                let _ = writeln!(out, "{}{} {} = {{0}};", ind, cty, tmp);
                for e in elems {
                    let ev = self.emit_expr(e, out, depth)?;
                    let _ = writeln!(out, "{}{}_insert(&{}, {});", ind, cty, tmp, ev);
                }
                Ok(tmp)
            }
            ExprKind::Index { target, index } => {
                let arr_ty = self.tc.node_types[&target.id];
                let cty = self.c_type(arr_ty);
                let tv = self.emit_expr(target, out, depth)?;
                let iv = self.emit_expr(index, out, depth)?;
                Ok(format!("{}_get({}, {})", cty, tv, iv))
            }
            ExprKind::TupleIndex { target, index, .. } => {
                let tv = self.emit_expr(target, out, depth)?;
                Ok(format!("({}).f{}", tv, index))
            }
            ExprKind::StructLit { fields, .. } => {
                let sty = self.tc.node_types[&expr.id];
                let cty = self.c_type(sty);
                let tmp = self.next_tmp();
                let mut inits = Vec::new();
                for f in fields {
                    let fv = self.emit_expr(&f.value, out, depth)?;
                    inits.push(format!(".{} = {}", self.sym(f.name), fv));
                }
                let _ = writeln!(out, "{}{} {} = {{ {} }};", ind, cty, tmp, inits.join(", "));
                Ok(tmp)
            }
            ExprKind::FieldAccess { object, field, .. } => {
                if let ExprKind::Var(_) = object.kind
                    && let Some(&def_id) = self.resolution.node_to_def.get(&object.id)
                    && self.resolution.def(def_id).kind == DefKind::Enum
                {
                    let ety = self.tc.node_types[&expr.id];
                    let cty = self.c_type(ety);
                    let variants = self.tc.enum_variants[&def_id].clone();
                    let tag = variants
                        .iter()
                        .position(|(vn, _, _)| *vn == *field)
                        .unwrap_or(0);
                    let tmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {{ .tag = {} }};", ind, cty, tmp, tag);
                    return Ok(tmp);
                }
                let ov = self.emit_expr(object, out, depth)?;
                let mut cur_ty = self.tc.node_types[&object.id];
                let mut deref_expr = format!("({})", ov);
                while let Type::Ref { inner, .. } = self.effective_type(cur_ty) {
                    deref_expr = format!("(*{})", deref_expr);
                    cur_ty = inner;
                }
                Ok(format!("{}.{}", deref_expr, self.sym(*field)))
            }
            ExprKind::Call { callee, args } => self.emit_call(expr, callee, args, out, depth),
            ExprKind::Pipe { lhs, rhs } => self.emit_pipe(lhs, rhs, out, depth),
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let res_ty = self.tc.node_types[&expr.id];
                let res_cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let _ = writeln!(out, "{}{} {} = {{0}};", ind, res_cty, tmp);
                let cv = self.emit_expr(cond, out, depth)?;
                let _ = writeln!(out, "{}if ({}) {{", ind, cv);
                if let Some(tv) = self.emit_block(then_block, out, depth + 1)?
                    && res_ty != self.tc.types.unit
                    && res_ty != self.tc.types.never
                {
                    let _ = writeln!(out, "{}    {} = {};", ind, tmp, tv);
                }
                if let Some(eb) = else_branch {
                    let _ = writeln!(out, "{}}} else {{", ind);
                    match eb {
                        ElseBranch::Block(b) => {
                            if let Some(ev) = self.emit_block(b, out, depth + 1)?
                                && res_ty != self.tc.types.unit
                                && res_ty != self.tc.types.never
                            {
                                let _ = writeln!(out, "{}    {} = {};", ind, tmp, ev);
                            }
                        }
                        ElseBranch::If(e) => {
                            let ev = self.emit_expr(e, out, depth + 1)?;
                            if res_ty != self.tc.types.unit && res_ty != self.tc.types.never {
                                let _ = writeln!(out, "{}    {} = {};", ind, tmp, ev);
                            }
                        }
                    }
                }
                let _ = writeln!(out, "{}}}", ind);
                Ok(tmp)
            }
            ExprKind::Match { scrutinee, arms } => {
                let scr_ty = self.tc.node_types[&scrutinee.id];
                let res_ty = self.tc.node_types[&expr.id];
                let res_cty = self.c_type(res_ty);
                let scr_val = self.emit_expr(scrutinee, out, depth)?;
                let scr_tmp = self.next_tmp();
                let scr_cty = self.c_type(scr_ty);
                let _ = writeln!(out, "{}{} {} = {};", ind, scr_cty, scr_tmp, scr_val);
                let res_tmp = self.next_tmp();
                let _ = writeln!(out, "{}{} {} = {{0}};", ind, res_cty, res_tmp);

                for (idx, arm) in arms.iter().enumerate() {
                    let prefix = if idx == 0 { "if" } else { "else if" };
                    let cond = self.pattern_cond(&arm.pattern, &scr_tmp, scr_ty);
                    let _ = writeln!(out, "{}{} ({}) {{", ind, prefix, cond);
                    self.emit_pattern_bindings(&arm.pattern, &scr_tmp, scr_ty, out, depth + 1);
                    let bv = self.emit_expr(&arm.body, out, depth + 1)?;
                    if res_ty != self.tc.types.unit && res_ty != self.tc.types.never {
                        let _ = writeln!(out, "{}    {} = {};", ind, res_tmp, bv);
                    }
                    let _ = writeln!(out, "{}}}", ind);
                }
                Ok(res_tmp)
            }
            ExprKind::Cast { expr: inner, .. } => {
                let v = self.emit_expr(inner, out, depth)?;
                let dst_ty = self.tc.node_types[&expr.id];
                let dst_c = self.c_type(dst_ty);
                Ok(format!("(({})({}))", dst_c, v))
            }
            ExprKind::Try(inner) => {
                let inner_ty = self.tc.node_types[&inner.id];
                let inner_cty = self.c_type(inner_ty);
                let iv = self.emit_expr(inner, out, depth)?;
                let tmp = self.next_tmp();
                let _ = writeln!(out, "{}{} {} = {};", ind, inner_cty, tmp, iv);
                // Ok / Some is tag 0 or variant index; check variant index for Err / None
                let (ok_tag, err_tag, is_option) =
                    if let Type::Applied { base, .. } = self.tc.types.get(inner_ty) {
                        let vars = &self.tc.enum_variants[base];
                        let ok = vars
                            .iter()
                            .position(|(n, _, _)| matches!(self.sym(*n), "Ok" | "Some"))
                            .unwrap_or(0);
                        let err = vars
                            .iter()
                            .position(|(n, _, _)| matches!(self.sym(*n), "Err" | "None"))
                            .unwrap_or(1);
                        let is_opt = vars.iter().any(|(n, _, _)| self.sym(*n) == "None");
                        (ok, err, is_opt)
                    } else {
                        (0, 1, false)
                    };
                let ret_cty = if self.current_ret_c.is_empty() {
                    inner_cty.clone()
                } else {
                    self.current_ret_c.clone()
                };
                let err_tmp = self.next_tmp();
                if is_option {
                    let _ = writeln!(
                        out,
                        "{}if ({}.tag == {}) {{ {} {} = {{0}}; {}.tag = {}; return {}; }}",
                        ind, tmp, err_tag, ret_cty, err_tmp, err_tmp, err_tag, err_tmp
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "{}if ({}.tag == {}) {{ {} {} = {{0}}; {}.tag = {}; {}.data.v{}.f0 = {}.data.v{}.f0; return {}; }}",
                        ind,
                        tmp,
                        err_tag,
                        ret_cty,
                        err_tmp,
                        err_tmp,
                        err_tag,
                        err_tmp,
                        err_tag,
                        tmp,
                        err_tag,
                        err_tmp
                    );
                }
                Ok(format!("{}.data.v{}.f0", tmp, ok_tag))
            }
            ExprKind::IfLet {
                pattern,
                expr: scrutinee,
                then_block,
                else_branch,
            } => {
                let scr_ty = self.tc.node_types[&scrutinee.id];
                let res_ty = self.tc.node_types[&expr.id];
                let res_cty = self.c_type(res_ty);
                let scr_val = self.emit_expr(scrutinee, out, depth)?;
                let scr_tmp = self.next_tmp();
                let scr_cty = self.c_type(scr_ty);
                let _ = writeln!(out, "{}{} {} = {};", ind, scr_cty, scr_tmp, scr_val);
                let res_tmp = self.next_tmp();
                let _ = writeln!(out, "{}{} {} = {{0}};", ind, res_cty, res_tmp);
                let cond = self.pattern_cond(pattern, &scr_tmp, scr_ty);
                let _ = writeln!(out, "{}if ({}) {{", ind, cond);
                self.emit_pattern_bindings(pattern, &scr_tmp, scr_ty, out, depth + 1);
                if let Some(tv) = self.emit_block(then_block, out, depth + 1)?
                    && res_ty != self.tc.types.unit
                    && res_ty != self.tc.types.never
                {
                    let _ = writeln!(out, "{}    {} = {};", ind, res_tmp, tv);
                }
                if let Some(eb) = else_branch {
                    let _ = writeln!(out, "{}}} else {{", ind);
                    match eb {
                        ElseBranch::Block(b) => {
                            if let Some(ev) = self.emit_block(b, out, depth + 1)?
                                && res_ty != self.tc.types.unit
                                && res_ty != self.tc.types.never
                            {
                                let _ = writeln!(out, "{}    {} = {};", ind, res_tmp, ev);
                            }
                        }
                        ElseBranch::If(e) => {
                            let ev = self.emit_expr(e, out, depth + 1)?;
                            if res_ty != self.tc.types.unit && res_ty != self.tc.types.never {
                                let _ = writeln!(out, "{}    {} = {};", ind, res_tmp, ev);
                            }
                        }
                    }
                }
                let _ = writeln!(out, "{}}}", ind);
                Ok(res_tmp)
            }
            ExprKind::Unsafe(b) => {
                let ty = self.tc.node_types[&expr.id];
                let tv = self.emit_block(b, out, depth)?;
                if ty != self.tc.types.unit && ty != self.tc.types.never {
                    Ok(tv.unwrap_or_else(|| "SWAN_UNIT".to_owned()))
                } else {
                    Ok("SWAN_UNIT".to_owned())
                }
            }
            ExprKind::Async(b) => {
                let fut_ty = self.tc.node_types[&expr.id];
                let fut_c = self.c_type(fut_ty);
                let Type::Future(inner) = self.effective_type(fut_ty) else {
                    return Err("error: async block does not have Future type\n".to_owned());
                };
                let inner_c = self.c_type(inner);
                let mut bound = HashSet::new();
                let mut seen = HashSet::new();
                let mut captures = Vec::new();
                self.walk_block_captures(b, &mut bound, &mut seen, &mut captures);

                let fid = self.next_tramp();
                let ctx_name = format!("swan_async_ctx_{}", fid);
                let worker_name = format!("swan_async_worker_{}", fid);
                let join_name = format!("swan_async_join_{}", fid);

                let mut cap_fields = String::new();
                for (idx, cap_def) in captures.iter().enumerate() {
                    let cap_ty = self.tc.def_types[cap_def];
                    let cap_c = self.c_type(cap_ty);
                    let _ = write!(cap_fields, "{} f{}; ", cap_c, idx);
                }
                let _ = writeln!(
                    self.type_defs,
                    "typedef struct {{\n    {}\n#ifdef _WIN32\n    void* _th;\n#else\n    pthread_t _th;\n#endif\n    {} _res;\n}} {};",
                    cap_fields, inner_c, ctx_name
                );

                let mut worker_body = String::new();
                let _ = writeln!(
                    worker_body,
                    "#ifdef _WIN32\nstatic DWORD WINAPI {}(LPVOID _raw) {{\n#else\nstatic void* {}(void* _raw) {{\n#endif",
                    worker_name, worker_name
                );
                let _ = writeln!(worker_body, "    {}* _ctx = ({}*)_raw;", ctx_name, ctx_name);
                for (idx, cap_def) in captures.iter().enumerate() {
                    let cap_ty = self.tc.def_types[cap_def];
                    let cap_c = self.c_type(cap_ty);
                    let _ = writeln!(
                        worker_body,
                        "    {} {} = _ctx->f{};",
                        cap_c,
                        self.var_c_name(*cap_def),
                        idx
                    );
                }
                if let Some(bv) = self.emit_block(b, &mut worker_body, 1)?
                    && inner != self.tc.types.unit
                    && inner != self.tc.types.never
                {
                    let _ = writeln!(worker_body, "    _ctx->_res = {};", bv);
                }
                let _ = writeln!(worker_body, "    return 0;\n}}");
                self.fn_defs.push_str(&worker_body);
                self.fn_defs.push('\n');

                let _ = writeln!(
                    self.fn_decls,
                    "static {} {}(void* _raw);",
                    inner_c, join_name
                );
                let _ = writeln!(
                    self.fn_defs,
                    "static {} {}(void* _raw) {{\n    {}* _ctx = ({}*)_raw;\n#ifdef _WIN32\n    WaitForSingleObject((HANDLE)_ctx->_th, INFINITE);\n    CloseHandle((HANDLE)_ctx->_th);\n#else\n    pthread_join(_ctx->_th, NULL);\n#endif\n    {} _r = _ctx->_res;\n    free(_ctx);\n    return _r;\n}}\n",
                    inner_c, join_name, ctx_name, ctx_name, inner_c
                );

                let ctx_tmp = self.next_tmp();
                let _ = writeln!(
                    out,
                    "{}{}* {} = ({}*)calloc(1, sizeof({}));",
                    ind, ctx_name, ctx_tmp, ctx_name, ctx_name
                );
                for (idx, cap_def) in captures.iter().enumerate() {
                    let _ = writeln!(
                        out,
                        "{}{}->f{} = {};",
                        ind,
                        ctx_tmp,
                        idx,
                        self.var_c_name(*cap_def)
                    );
                }
                let _ = writeln!(
                    out,
                    "{}#ifdef _WIN32\n{}    {}->_th = (void*)CreateThread(NULL, 0, {}, {}, 0, NULL);\n{}#else\n{}    pthread_create(&{}->_th, NULL, {}, {});\n{}#endif",
                    ind,
                    ind,
                    ctx_tmp,
                    worker_name,
                    ctx_tmp,
                    ind,
                    ind,
                    ctx_tmp,
                    worker_name,
                    ctx_tmp,
                    ind
                );
                let fut_tmp = self.next_tmp();
                let _ = writeln!(
                    out,
                    "{}{} {} = {{ {}, {} }};",
                    ind, fut_c, fut_tmp, ctx_tmp, join_name
                );
                Ok(fut_tmp)
            }
            ExprKind::Await(inner) => {
                let fv = self.emit_expr(inner, out, depth)?;
                let ftmp = self.next_tmp();
                let fty = self.tc.node_types[&inner.id];
                let fc = self.c_type(fty);
                let _ = writeln!(out, "{}{} {} = {};", ind, fc, ftmp, fv);
                Ok(format!("{}.join({}.ctx)", ftmp, ftmp))
            }
            ExprKind::Block(b) => {
                let ty = self.tc.node_types[&expr.id];
                let tv = self.emit_block(b, out, depth)?;
                if ty != self.tc.types.unit && ty != self.tc.types.never {
                    Ok(tv.unwrap_or_else(|| "SWAN_UNIT".to_owned()))
                } else {
                    Ok("SWAN_UNIT".to_owned())
                }
            }
            ExprKind::Closure { params, body } => {
                let clos_ty = self.tc.node_types[&expr.id];
                let fnptr_c = self.c_type(clos_ty);
                let Type::Function { params: ptys, ret } = self.effective_type(clos_ty) else {
                    return Err("error: closure does not have function type\n".to_owned());
                };
                let captures = self.collect_closure_captures(params, body);
                let cid = self.next_tramp();
                let fn_name = format!("swan_clos_fn_{}", cid);
                let env_name = format!("swan_clos_env_{}", cid);

                if !captures.is_empty() {
                    let mut env_fields = String::new();
                    for (idx, cap_def) in captures.iter().enumerate() {
                        let cap_ty = self.tc.def_types[cap_def];
                        let cap_c = self.c_type(cap_ty);
                        let _ = write!(env_fields, "{} f{}; ", cap_c, idx);
                    }
                    let _ = writeln!(
                        self.type_defs,
                        "typedef struct {{ {}}} {};",
                        env_fields, env_name
                    );
                }

                let ret_c = self.c_type(ret);
                let mut sig_params = vec!["void* _raw_env".to_owned()];
                for (p, pty) in params.iter().zip(ptys.iter()) {
                    let pdef = self.resolution.node_to_def[&p.id];
                    let pc = self.c_type(*pty);
                    sig_params.push(format!("{} {}", pc, self.var_c_name(pdef)));
                }
                let sig = format!("static {} {}({})", ret_c, fn_name, sig_params.join(", "));
                let _ = writeln!(self.fn_decls, "{};", sig);

                let prev_mut = std::mem::take(&mut self.mut_params);
                let mut body_out = String::new();
                let _ = writeln!(body_out, "{} {{", sig);
                if captures.is_empty() {
                    let _ = writeln!(body_out, "    (void)_raw_env;");
                } else {
                    let _ = writeln!(
                        body_out,
                        "    {}* _env = ({}*)_raw_env;",
                        env_name, env_name
                    );
                    for (idx, cap_def) in captures.iter().enumerate() {
                        let cap_ty = self.tc.def_types[cap_def];
                        let cap_c = self.c_type(cap_ty);
                        let _ = writeln!(
                            body_out,
                            "    {} {} = _env->f{};",
                            cap_c,
                            self.var_c_name(*cap_def),
                            idx
                        );
                    }
                }
                let bval = self.emit_expr(body, &mut body_out, 1)?;
                let resolved_ret = self.resolve_ty_id(ret);
                if resolved_ret != self.tc.types.unit && resolved_ret != self.tc.types.never {
                    let _ = writeln!(body_out, "    return {};", bval);
                } else {
                    let _ = writeln!(body_out, "    (void)({});", bval);
                    let _ = writeln!(body_out, "    return SWAN_UNIT;");
                }
                let _ = writeln!(body_out, "}}");
                self.fn_defs.push_str(&body_out);
                self.mut_params = prev_mut;

                let tmp = self.next_tmp();
                if captures.is_empty() {
                    let _ = writeln!(
                        out,
                        "{}{} {} = {{ .fn = {}, .env = NULL }};",
                        ind, fnptr_c, tmp, fn_name
                    );
                } else {
                    let env_tmp = self.next_tmp();
                    let _ = writeln!(
                        out,
                        "{}{}* {} = ({}*)malloc(sizeof({}));",
                        ind, env_name, env_tmp, env_name, env_name
                    );
                    for (idx, cap_def) in captures.iter().enumerate() {
                        let cap_expr = if self.mut_params.contains(cap_def) {
                            format!("(*{})", self.var_c_name(*cap_def))
                        } else {
                            self.var_c_name(*cap_def)
                        };
                        let _ = writeln!(out, "{}{}->f{} = {};", ind, env_tmp, idx, cap_expr);
                    }
                    let _ = writeln!(
                        out,
                        "{}{} {} = {{ .fn = {}, .env = {} }};",
                        ind, fnptr_c, tmp, fn_name, env_tmp
                    );
                }
                Ok(tmp)
            }
        }
    }

    fn emit_lvalue(
        &mut self,
        expr: &Expr,
        out: &mut String,
        depth: usize,
    ) -> Result<String, String> {
        match &expr.kind {
            ExprKind::Var(_) => {
                let def_id = self.resolution.node_to_def[&expr.id];
                if self.mut_params.contains(&def_id) {
                    Ok(format!("(*{})", self.var_c_name(def_id)))
                } else {
                    Ok(self.var_c_name(def_id))
                }
            }
            ExprKind::Unary {
                op: UnaryOp::Deref,
                expr: ptr_expr,
            } => {
                let pv = self.emit_expr(ptr_expr, out, depth)?;
                Ok(format!("(*({}))", pv))
            }
            ExprKind::FieldAccess { object, field, .. } => {
                let ov = self.emit_lvalue(object, out, depth)?;
                Ok(format!("{}.{}", ov, self.sym(*field)))
            }
            _ => self.emit_expr(expr, out, depth),
        }
    }

    fn emit_call(
        &mut self,
        call_expr: &Expr,
        callee: &Expr,
        args: &[Expr],
        out: &mut String,
        depth: usize,
    ) -> Result<String, String> {
        let ind = Self::indent_str(depth);
        if let ExprKind::Var(_) = callee.kind {
            let def_id = self.resolution.node_to_def[&callee.id];
            match self.resolution.def(def_id).kind {
                DefKind::BuiltinPrint => {
                    let av = self.emit_expr(&args[0], out, depth)?;
                    let aty = self.tc.node_types[&args[0].id];
                    match self.effective_type(aty) {
                        Type::Int => {
                            let _ = writeln!(out, "{}printf(\"%\" PRId64 \"\\n\", {});", ind, av);
                        }
                        Type::Float => {
                            let _ = writeln!(out, "{}printf(\"%g\\n\", {});", ind, av);
                        }
                        Type::Bool => {
                            let _ = writeln!(
                                out,
                                "{}printf(\"%s\\n\", ({}) ? \"true\" : \"false\");",
                                ind, av
                            );
                        }
                        Type::Char => {
                            let _ = writeln!(out, "{}printf(\"%c\\n\", (int)({}));", ind, av);
                        }
                        Type::String => {
                            let _ = writeln!(out, "{}printf(\"%s\\n\", {});", ind, av);
                        }
                        _ => {
                            let needs_temp = matches!(
                                self.effective_type(aty),
                                Type::Array(_)
                                    | Type::Tuple(_)
                                    | Type::Map(_, _)
                                    | Type::Set(_)
                                    | Type::Range
                            );
                            if needs_temp {
                                let tmp = self.next_tmp();
                                let cty = self.c_type(aty);
                                let _ = writeln!(out, "{} {} {} = {};", ind, cty, tmp, av);
                                self.emit_composite_print(out, &ind, &tmp, aty);
                            } else {
                                self.emit_composite_print(out, &ind, &av, aty);
                            }
                            let _ = writeln!(out, "{}printf(\"\\n\");", ind);
                        }
                    }
                    return Ok("SWAN_UNIT".to_owned());
                }
                DefKind::BuiltinAssert => {
                    let av = self.emit_expr(&args[0], out, depth)?;
                    let _ = writeln!(
                        out,
                        "{}if (!({})) {{ fprintf(stderr, \"panic: assertion failed\\n\"); exit(1); }}",
                        ind, av
                    );
                    return Ok("SWAN_UNIT".to_owned());
                }
                DefKind::BuiltinPanic => {
                    let av = self.emit_expr(&args[0], out, depth)?;
                    let _ = writeln!(
                        out,
                        "{}fprintf(stderr, \"panic: %s\\n\", {}); exit(1);",
                        ind, av
                    );
                    return Ok("SWAN_UNIT".to_owned());
                }
                DefKind::EnumVariant => {
                    let vname = self.resolution.def(def_id).name;
                    let (enum_def, _) = self.resolution.prelude_variants[&vname];
                    let res_ty = self.tc.node_types[&call_expr.id];
                    let cty = self.c_type(res_ty);
                    let variants = self.tc.enum_variants[&enum_def].clone();
                    let tag = variants
                        .iter()
                        .position(|(_, vd, _)| *vd == def_id)
                        .unwrap_or(0);
                    let mut field_vals = Vec::new();
                    for (i, a) in args.iter().enumerate() {
                        let av = self.emit_expr(a, out, depth)?;
                        field_vals.push(format!(".f{} = {}", i, av));
                    }
                    let tmp = self.next_tmp();
                    let _ = writeln!(
                        out,
                        "{}{} {} = {{ .tag = {}, .data.v{} = {{ {} }} }};",
                        ind,
                        cty,
                        tmp,
                        tag,
                        tag,
                        field_vals.join(", ")
                    );
                    return Ok(tmp);
                }
                DefKind::Function => {
                    let modes = self
                        .resolution
                        .fn_param_modes
                        .get(&def_id)
                        .cloned()
                        .unwrap_or_default();
                    let mut c_args = Vec::new();
                    for (idx, a) in args.iter().enumerate() {
                        if modes.get(idx) == Some(&ParamMode::Mut) {
                            let lv = self.emit_lvalue(a, out, depth)?;
                            c_args.push(format!("&({})", lv));
                        } else {
                            c_args.push(self.emit_expr(a, out, depth)?);
                        }
                    }
                    let cname = if !self
                        .tc
                        .generic_params
                        .get(&def_id)
                        .map(|g| g.is_empty())
                        .unwrap_or(true)
                    {
                        let mut call_subst = HashMap::new();
                        if let Some(&gen_ty) = self.tc.def_types.get(&def_id)
                            && let Type::Function {
                                params: gparams,
                                ret: gret,
                            } = self.tc.types.get(gen_ty).clone()
                        {
                            for (gp, a) in gparams.iter().zip(args.iter()) {
                                self.unify_subst(*gp, self.tc.node_types[&a.id], &mut call_subst);
                            }
                            self.unify_subst(
                                gret,
                                self.tc.node_types[&call_expr.id],
                                &mut call_subst,
                            );
                        }
                        self.ensure_mono_fn(def_id, &call_subst)?
                    } else {
                        self.fn_c_name(def_id)
                    };
                    return Ok(format!("{}({})", cname, c_args.join(", ")));
                }
                _ => {}
            }
        }

        if let ExprKind::FieldAccess { object, field, .. } = &callee.kind {
            if let ExprKind::Var(_) = object.kind
                && let Some(&obj_def) = self.resolution.node_to_def.get(&object.id)
            {
                if Some(obj_def) == self.resolution.map_def && self.sym(*field) == "new" {
                    let res_ty = self.tc.node_types[&call_expr.id];
                    let cty = self.c_type(res_ty);
                    let tmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {{0}};", ind, cty, tmp);
                    return Ok(tmp);
                }
                if Some(obj_def) == self.resolution.set_def {
                    let fname = self.sym(*field);
                    if fname == "new" {
                        let res_ty = self.tc.node_types[&call_expr.id];
                        let cty = self.c_type(res_ty);
                        let tmp = self.next_tmp();
                        let _ = writeln!(out, "{}{} {} = {{0}};", ind, cty, tmp);
                        return Ok(tmp);
                    }
                    if fname == "from" {
                        let res_ty = self.tc.node_types[&call_expr.id];
                        let cty = self.c_type(res_ty);
                        let arr_ty = self.tc.node_types[&args[0].id];
                        let acty = self.c_type(arr_ty);
                        let av = self.emit_expr(&args[0], out, depth)?;
                        let atmp = self.next_tmp();
                        let tmp = self.next_tmp();
                        let idx = self.next_tmp();
                        let _ = writeln!(out, "{}{} {} = {};", ind, acty, atmp, av);
                        let _ = writeln!(out, "{}{} {} = {{0}};", ind, cty, tmp);
                        let _ = writeln!(
                            out,
                            "{}for (size_t {} = 0; {} < {}.len; {}++) {{ {}_insert(&{}, {}.data[{}]); }}",
                            ind, idx, idx, atmp, idx, cty, tmp, atmp, idx
                        );
                        return Ok(tmp);
                    }
                }
                if self.resolution.def(obj_def).kind == DefKind::Module {
                    let (fn_def, _) = self.resolution.module_exports[&(obj_def, *field)];
                    if let DefKind::StdBuiltin { sig } = self.resolution.def(fn_def).kind {
                        return self.emit_std_call(call_expr, sig, args, out, depth);
                    }
                    let mut c_args = Vec::new();
                    for a in args {
                        c_args.push(self.emit_expr(a, out, depth)?);
                    }
                    return Ok(format!("{}({})", self.fn_c_name(fn_def), c_args.join(", ")));
                }
                if self.resolution.def(obj_def).kind == DefKind::Enum {
                    let res_ty = self.tc.node_types[&call_expr.id];
                    let cty = self.c_type(res_ty);
                    let variants = self.tc.enum_variants[&obj_def].clone();
                    let tag = variants
                        .iter()
                        .position(|(vn, _, _)| *vn == *field)
                        .unwrap_or(0);
                    let mut field_vals = Vec::new();
                    for (i, a) in args.iter().enumerate() {
                        let av = self.emit_expr(a, out, depth)?;
                        field_vals.push(format!(".f{} = {}", i, av));
                    }
                    let tmp = self.next_tmp();
                    let _ = writeln!(
                        out,
                        "{}{} {} = {{ .tag = {}, .data.v{} = {{ {} }} }};",
                        ind,
                        cty,
                        tmp,
                        tag,
                        tag,
                        field_vals.join(", ")
                    );
                    return Ok(tmp);
                }
            }

            let obj_ty = self.tc.node_types[&object.id];
            let mname = self.sym(*field);
            match (self.tc.types.get(obj_ty).clone(), mname) {
                (Type::Array(_), "len") | (Type::Map(_, _), "len") | (Type::Set(_), "len") => {
                    let ov = self.emit_expr(object, out, depth)?;
                    return Ok(format!("((int64_t)({}).len)", ov));
                }
                (Type::String, "len") => {
                    let ov = self.emit_expr(object, out, depth)?;
                    return Ok(format!("((int64_t)strlen({}))", ov));
                }
                (Type::Array(_), "is_empty")
                | (Type::Map(_, _), "is_empty")
                | (Type::Set(_), "is_empty") => {
                    let ov = self.emit_expr(object, out, depth)?;
                    return Ok(format!("(({}).len == 0)", ov));
                }
                (Type::Map(_, _), "set" | "insert") => {
                    let mcty = self.c_type(obj_ty);
                    let olv = self.emit_lvalue(object, out, depth)?;
                    let kv = self.emit_expr(&args[0], out, depth)?;
                    let vv = self.emit_expr(&args[1], out, depth)?;
                    let _ = writeln!(out, "{}{}_set(&({}), {}, {});", ind, mcty, olv, kv, vv);
                    return Ok("SWAN_UNIT".to_owned());
                }
                (Type::Map(_, v_ty), "get") => {
                    let mcty = self.c_type(obj_ty);
                    let ov = self.emit_expr(object, out, depth)?;
                    let mtmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, mcty, mtmp, ov);
                    let kv = self.emit_expr(&args[0], out, depth)?;
                    let res_ty = self.tc.node_types[&call_expr.id];
                    let rcty = self.c_type(res_ty);
                    let vcty = self.c_type(v_ty);
                    let rtmp = self.next_tmp();
                    let vtmp = self.next_tmp();
                    let opt_def = self.resolution.option_def.expect("Option");
                    let vars = &self.tc.enum_variants[&opt_def];
                    let some_tag = vars
                        .iter()
                        .position(|(n, _, _)| self.sym(*n) == "Some")
                        .unwrap_or(0);
                    let none_tag = vars
                        .iter()
                        .position(|(n, _, _)| self.sym(*n) == "None")
                        .unwrap_or(1);
                    let _ = writeln!(
                        out,
                        "{}{} {} = {{0}}; {} {}; if ({}_try_get(&{}, {}, &{})) {{ {}.tag = {}; {}.data.v{}.f0 = {}; }} else {{ {}.tag = {}; }}",
                        ind,
                        rcty,
                        rtmp,
                        vcty,
                        vtmp,
                        mcty,
                        mtmp,
                        kv,
                        vtmp,
                        rtmp,
                        some_tag,
                        rtmp,
                        some_tag,
                        vtmp,
                        rtmp,
                        none_tag
                    );
                    return Ok(rtmp);
                }
                (Type::Map(_, _), "has" | "contains") => {
                    let mcty = self.c_type(obj_ty);
                    let ov = self.emit_expr(object, out, depth)?;
                    let mtmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, mcty, mtmp, ov);
                    let kv = self.emit_expr(&args[0], out, depth)?;
                    return Ok(format!("{}_has(&{}, {})", mcty, mtmp, kv));
                }
                (Type::Map(_, _), "remove") => {
                    let mcty = self.c_type(obj_ty);
                    let olv = self.emit_lvalue(object, out, depth)?;
                    let kv = self.emit_expr(&args[0], out, depth)?;
                    return Ok(format!("{}_remove(&({}), {})", mcty, olv, kv));
                }
                (Type::Map(_, _), "keys") => {
                    let mcty = self.c_type(obj_ty);
                    let ov = self.emit_expr(object, out, depth)?;
                    let mtmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, mcty, mtmp, ov);
                    let res_ty = self.tc.node_types[&call_expr.id];
                    let acty = self.c_type(res_ty);
                    let rtmp = self.next_tmp();
                    let idx = self.next_tmp();
                    let _ = writeln!(
                        out,
                        "{}{} {} = {{0}}; for (size_t {} = 0; {} < {}.len; {}++) {{ {}_push(&{}, {}.items[{}].key); }}",
                        ind, acty, rtmp, idx, idx, mtmp, idx, acty, rtmp, mtmp, idx
                    );
                    return Ok(rtmp);
                }
                (Type::Set(_), "insert" | "add") => {
                    let scty = self.c_type(obj_ty);
                    let olv = self.emit_lvalue(object, out, depth)?;
                    let vv = self.emit_expr(&args[0], out, depth)?;
                    return Ok(format!("{}_insert(&({}), {})", scty, olv, vv));
                }
                (Type::Set(_), "has" | "contains") => {
                    let scty = self.c_type(obj_ty);
                    let ov = self.emit_expr(object, out, depth)?;
                    let stmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, scty, stmp, ov);
                    let vv = self.emit_expr(&args[0], out, depth)?;
                    return Ok(format!("{}_has(&{}, {})", scty, stmp, vv));
                }
                (Type::Set(_), "remove") => {
                    let scty = self.c_type(obj_ty);
                    let olv = self.emit_lvalue(object, out, depth)?;
                    let vv = self.emit_expr(&args[0], out, depth)?;
                    return Ok(format!("{}_remove(&({}), {})", scty, olv, vv));
                }
                (Type::Set(_), "values") => {
                    let scty = self.c_type(obj_ty);
                    let ov = self.emit_expr(object, out, depth)?;
                    let stmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, scty, stmp, ov);
                    let res_ty = self.tc.node_types[&call_expr.id];
                    let acty = self.c_type(res_ty);
                    let rtmp = self.next_tmp();
                    let idx = self.next_tmp();
                    let _ = writeln!(
                        out,
                        "{}{} {} = {{0}}; for (size_t {} = 0; {} < {}.len; {}++) {{ {}_push(&{}, {}.items[{}]); }}",
                        ind, acty, rtmp, idx, idx, stmp, idx, acty, rtmp, stmp, idx
                    );
                    return Ok(rtmp);
                }
                (Type::String, "is_empty") => {
                    let ov = self.emit_expr(object, out, depth)?;
                    return Ok(format!("(strlen({}) == 0)", ov));
                }
                (Type::Array(_), "push") => {
                    let acty = self.c_type(obj_ty);
                    let olv = self.emit_lvalue(object, out, depth)?;
                    let av = self.emit_expr(&args[0], out, depth)?;
                    let _ = writeln!(out, "{}{}_push(&({}), {});", ind, acty, olv, av);
                    return Ok("SWAN_UNIT".to_owned());
                }
                (Type::Array(_), "pop") => {
                    let olv = self.emit_lvalue(object, out, depth)?;
                    let res_ty = self.tc.node_types[&call_expr.id];
                    let cty = self.c_type(res_ty);
                    let tmp = self.next_tmp();
                    let opt_def = self.resolution.option_def.expect("Option");
                    let vars = &self.tc.enum_variants[&opt_def];
                    let some_tag = vars
                        .iter()
                        .position(|(n, _, _)| self.sym(*n) == "Some")
                        .unwrap_or(0);
                    let none_tag = vars
                        .iter()
                        .position(|(n, _, _)| self.sym(*n) == "None")
                        .unwrap_or(1);
                    let _ = writeln!(
                        out,
                        "{}{} {} = {{0}}; if (({}).len > 0) {{ {}.tag = {}; {}.data.v{}.f0 = ({}).data[--({}).len]; }} else {{ {}.tag = {}; }}",
                        ind, cty, tmp, olv, tmp, some_tag, tmp, some_tag, olv, olv, tmp, none_tag
                    );
                    return Ok(tmp);
                }
                (Type::Array(_), "map") => {
                    let arr_c = self.c_type(obj_ty);
                    let ov = self.emit_expr(object, out, depth)?;
                    let arr_tmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, arr_c, arr_tmp, ov);
                    let f_ty = self.tc.node_types[&args[0].id];
                    let f_c = self.c_type(f_ty);
                    let fv = self.emit_expr(&args[0], out, depth)?;
                    let f_tmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, f_c, f_tmp, fv);
                    let res_ty = self.tc.node_types[&call_expr.id];
                    let res_c = self.c_type(res_ty);
                    let res_tmp = self.next_tmp();
                    let idx_tmp = self.next_tmp();
                    let _ = writeln!(
                        out,
                        "{}{} {} = {{0}};\n{}for (size_t {} = 0; {} < {}.len; {}++) {{ {}_push(&{}, {}.fn({}.env, {}.data[{}])); }}",
                        ind,
                        res_c,
                        res_tmp,
                        ind,
                        idx_tmp,
                        idx_tmp,
                        arr_tmp,
                        idx_tmp,
                        res_c,
                        res_tmp,
                        f_tmp,
                        f_tmp,
                        arr_tmp,
                        idx_tmp
                    );
                    return Ok(res_tmp);
                }
                (Type::Array(_), "filter") => {
                    let arr_c = self.c_type(obj_ty);
                    let ov = self.emit_expr(object, out, depth)?;
                    let arr_tmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, arr_c, arr_tmp, ov);
                    let f_ty = self.tc.node_types[&args[0].id];
                    let f_c = self.c_type(f_ty);
                    let fv = self.emit_expr(&args[0], out, depth)?;
                    let f_tmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, f_c, f_tmp, fv);
                    let res_tmp = self.next_tmp();
                    let idx_tmp = self.next_tmp();
                    let _ = writeln!(
                        out,
                        "{}{} {} = {{0}};\n{}for (size_t {} = 0; {} < {}.len; {}++) {{ if ({}.fn({}.env, {}.data[{}])) {{ {}_push(&{}, {}.data[{}]); }} }}",
                        ind,
                        arr_c,
                        res_tmp,
                        ind,
                        idx_tmp,
                        idx_tmp,
                        arr_tmp,
                        idx_tmp,
                        f_tmp,
                        f_tmp,
                        arr_tmp,
                        idx_tmp,
                        arr_c,
                        res_tmp,
                        arr_tmp,
                        idx_tmp
                    );
                    return Ok(res_tmp);
                }
                (Type::Array(_), "reduce") => {
                    let arr_c = self.c_type(obj_ty);
                    let ov = self.emit_expr(object, out, depth)?;
                    let arr_tmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, arr_c, arr_tmp, ov);
                    let acc_ty = self.tc.node_types[&call_expr.id];
                    let acc_c = self.c_type(acc_ty);
                    let init_v = self.emit_expr(&args[0], out, depth)?;
                    let acc_tmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, acc_c, acc_tmp, init_v);
                    let f_ty = self.tc.node_types[&args[1].id];
                    let f_c = self.c_type(f_ty);
                    let fv = self.emit_expr(&args[1], out, depth)?;
                    let f_tmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, f_c, f_tmp, fv);
                    let idx_tmp = self.next_tmp();
                    let _ = writeln!(
                        out,
                        "{}for (size_t {} = 0; {} < {}.len; {}++) {{ {} = {}.fn({}.env, {}, {}.data[{}]); }}",
                        ind,
                        idx_tmp,
                        idx_tmp,
                        arr_tmp,
                        idx_tmp,
                        acc_tmp,
                        f_tmp,
                        f_tmp,
                        acc_tmp,
                        arr_tmp,
                        idx_tmp
                    );
                    return Ok(acc_tmp);
                }
                (Type::Array(_), "any") => {
                    let arr_c = self.c_type(obj_ty);
                    let ov = self.emit_expr(object, out, depth)?;
                    let arr_tmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, arr_c, arr_tmp, ov);
                    let f_ty = self.tc.node_types[&args[0].id];
                    let f_c = self.c_type(f_ty);
                    let fv = self.emit_expr(&args[0], out, depth)?;
                    let f_tmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, f_c, f_tmp, fv);
                    let res_tmp = self.next_tmp();
                    let idx_tmp = self.next_tmp();
                    let _ = writeln!(
                        out,
                        "{}bool {} = false;\n{}for (size_t {} = 0; {} < {}.len; {}++) {{ if ({}.fn({}.env, {}.data[{}])) {{ {} = true; break; }} }}",
                        ind,
                        res_tmp,
                        ind,
                        idx_tmp,
                        idx_tmp,
                        arr_tmp,
                        idx_tmp,
                        f_tmp,
                        f_tmp,
                        arr_tmp,
                        idx_tmp,
                        res_tmp
                    );
                    return Ok(res_tmp);
                }
                (Type::Array(_), "all") => {
                    let arr_c = self.c_type(obj_ty);
                    let ov = self.emit_expr(object, out, depth)?;
                    let arr_tmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, arr_c, arr_tmp, ov);
                    let f_ty = self.tc.node_types[&args[0].id];
                    let f_c = self.c_type(f_ty);
                    let fv = self.emit_expr(&args[0], out, depth)?;
                    let f_tmp = self.next_tmp();
                    let _ = writeln!(out, "{}{} {} = {};", ind, f_c, f_tmp, fv);
                    let res_tmp = self.next_tmp();
                    let idx_tmp = self.next_tmp();
                    let _ = writeln!(
                        out,
                        "{}bool {} = true;\n{}for (size_t {} = 0; {} < {}.len; {}++) {{ if (!{}.fn({}.env, {}.data[{}])) {{ {} = false; break; }} }}",
                        ind,
                        res_tmp,
                        ind,
                        idx_tmp,
                        idx_tmp,
                        arr_tmp,
                        idx_tmp,
                        f_tmp,
                        f_tmp,
                        arr_tmp,
                        idx_tmp,
                        res_tmp
                    );
                    return Ok(res_tmp);
                }
                (Type::Int, "to_float") => {
                    let ov = self.emit_expr(object, out, depth)?;
                    return Ok(format!("((double)({}))", ov));
                }
                (Type::Float, "to_int") => {
                    let ov = self.emit_expr(object, out, depth)?;
                    return Ok(format!("((int64_t)({}))", ov));
                }
                (Type::Bool, "to_int") => {
                    let ov = self.emit_expr(object, out, depth)?;
                    return Ok(format!("((int64_t)(({}) ? 1 : 0))", ov));
                }
                (Type::Char, "to_int") => {
                    let ov = self.emit_expr(object, out, depth)?;
                    return Ok(format!("((int64_t)({}))", ov));
                }
                (Type::Int, "to_string") => {
                    let ov = self.emit_expr(object, out, depth)?;
                    return Ok(format!("swan_fmt_int({})", ov));
                }
                (Type::Float, "to_string") => {
                    let ov = self.emit_expr(object, out, depth)?;
                    return Ok(format!("swan_fmt_float({})", ov));
                }
                (Type::Bool, "to_string") => {
                    let ov = self.emit_expr(object, out, depth)?;
                    return Ok(format!("swan_fmt_bool({})", ov));
                }
                (Type::Char, "to_string") => {
                    let ov = self.emit_expr(object, out, depth)?;
                    return Ok(format!("swan_fmt_char({})", ov));
                }
                (Type::String, "to_string") => {
                    return self.emit_expr(object, out, depth);
                }
                (Type::String, "parse_int") => {
                    let sv = self.emit_expr(object, out, depth)?;
                    let res_ty = self.tc.node_types[&call_expr.id];
                    let cty = self.c_type(res_ty);
                    let tmp = self.next_tmp();
                    let opt_def = self.resolution.option_def.expect("Option");
                    let vars = &self.tc.enum_variants[&opt_def];
                    let some_tag = vars
                        .iter()
                        .position(|(n, _, _)| self.sym(*n) == "Some")
                        .unwrap_or(0);
                    let none_tag = vars
                        .iter()
                        .position(|(n, _, _)| self.sym(*n) == "None")
                        .unwrap_or(1);
                    let _ = writeln!(
                        out,
                        "{}{} {} = {{0}}; {{ int64_t _pv = 0; if (swan_try_parse_int({}, &_pv)) {{ {}.tag = {}; {}.data.v{}.f0 = _pv; }} else {{ {}.tag = {}; }} }}",
                        ind, cty, tmp, sv, tmp, some_tag, tmp, some_tag, tmp, none_tag
                    );
                    return Ok(tmp);
                }
                (Type::String, "parse_float") => {
                    let sv = self.emit_expr(object, out, depth)?;
                    let res_ty = self.tc.node_types[&call_expr.id];
                    let cty = self.c_type(res_ty);
                    let tmp = self.next_tmp();
                    let opt_def = self.resolution.option_def.expect("Option");
                    let vars = &self.tc.enum_variants[&opt_def];
                    let some_tag = vars
                        .iter()
                        .position(|(n, _, _)| self.sym(*n) == "Some")
                        .unwrap_or(0);
                    let none_tag = vars
                        .iter()
                        .position(|(n, _, _)| self.sym(*n) == "None")
                        .unwrap_or(1);
                    let _ = writeln!(
                        out,
                        "{}{} {} = {{0}}; {{ double _pv = 0.0; if (swan_try_parse_float({}, &_pv)) {{ {}.tag = {}; {}.data.v{}.f0 = _pv; }} else {{ {}.tag = {}; }} }}",
                        ind, cty, tmp, sv, tmp, some_tag, tmp, some_tag, tmp, none_tag
                    );
                    return Ok(tmp);
                }
                (Type::String, "chars") => {
                    let sv = self.emit_expr(object, out, depth)?;
                    let res_ty = self.tc.node_types[&call_expr.id];
                    let cty = self.c_type(res_ty);
                    let tmp = self.next_tmp();
                    let _ = writeln!(
                        out,
                        "{}{} {} = {{0}}; {{ const unsigned char* _cs = (const unsigned char*)({}); while (*_cs) {{ uint32_t _cp = *_cs++; {}_push(&{}, _cp); }} }}",
                        ind, cty, tmp, sv, cty, tmp
                    );
                    return Ok(tmp);
                }
                _ => {}
            }

            let (type_def, applied_args) = match self.effective_type(obj_ty) {
                Type::Struct(d) | Type::Enum(d) => (d, None),
                Type::Applied { base, args } => (base, Some(args)),
                _ => unreachable!("typechecked method receiver"),
            };
            let method_def = self.resolution.methods[&(type_def, *field)];
            let mut c_args = vec![self.emit_expr(object, out, depth)?];
            for a in args {
                c_args.push(self.emit_expr(a, out, depth)?);
            }
            let cname = if let Some(targs) = applied_args {
                let mut method_subst = HashMap::new();
                if let Some(gps) = self.tc.generic_params.get(&type_def) {
                    for (gp, ta) in gps.iter().zip(targs.iter()) {
                        method_subst.insert(*gp, self.resolve_ty_id(*ta));
                    }
                }
                if let Some(&gen_ty) = self.tc.def_types.get(&method_def)
                    && let Type::Function {
                        params: gparams,
                        ret: gret,
                    } = self.tc.types.get(gen_ty).clone()
                {
                    for (gp, a) in gparams.iter().skip(1).zip(args.iter()) {
                        self.unify_subst(*gp, self.tc.node_types[&a.id], &mut method_subst);
                    }
                    self.unify_subst(gret, self.tc.node_types[&call_expr.id], &mut method_subst);
                }
                self.ensure_mono_fn(method_def, &method_subst)?
            } else {
                self.fn_c_name(method_def)
            };
            return Ok(format!("{}({})", cname, c_args.join(", ")));
        }

        let callee_ty = self.tc.node_types[&callee.id];
        if let Type::Function { .. } = self.effective_type(callee_ty) {
            let cty = self.c_type(callee_ty);
            let cv = self.emit_expr(callee, out, depth)?;
            let fn_tmp = self.next_tmp();
            let _ = writeln!(out, "{}{} {} = {};", ind, cty, fn_tmp, cv);
            let mut c_args = vec![format!("{}.env", fn_tmp)];
            for a in args {
                c_args.push(self.emit_expr(a, out, depth)?);
            }
            return Ok(format!("{}.fn({})", fn_tmp, c_args.join(", ")));
        }

        Err("error: unsupported indirect call in native C codegen\n".to_owned())
    }

    fn emit_std_call(
        &mut self,
        call_expr: &Expr,
        sig: &crate::stdlib::StdFnSig,
        args: &[Expr],
        out: &mut String,
        depth: usize,
    ) -> Result<String, String> {
        let ind = Self::indent_str(depth);
        let mut c_args = Vec::with_capacity(args.len());
        for a in args {
            c_args.push(self.emit_expr(a, out, depth)?);
        }
        match (sig.module, sig.name) {
            ("math", "abs") => Ok(format!("swan_std_math_abs({})", c_args[0])),
            ("math", "abs_f") => Ok(format!("fabs({})", c_args[0])),
            ("math", "min") => Ok(format!("swan_std_math_min({}, {})", c_args[0], c_args[1])),
            ("math", "max") => Ok(format!("swan_std_math_max({}, {})", c_args[0], c_args[1])),
            ("math", "clamp") => Ok(format!(
                "swan_std_math_clamp({}, {}, {})",
                c_args[0], c_args[1], c_args[2]
            )),
            ("math", "pow") => Ok(format!("pow({}, {})", c_args[0], c_args[1])),
            ("math", "sqrt") => Ok(format!("sqrt({})", c_args[0])),
            ("math", "floor") => Ok(format!("floor({})", c_args[0])),
            ("math", "ceil") => Ok(format!("ceil({})", c_args[0])),
            ("math", "sin") => Ok(format!("sin({})", c_args[0])),
            ("math", "cos") => Ok(format!("cos({})", c_args[0])),
            ("math", "log") => Ok(format!("log({})", c_args[0])),
            ("math", "pi") => Ok("3.14159265358979323846".to_owned()),
            ("math", "e") => Ok("2.71828182845904523536".to_owned()),
            ("math", "rand_int") => Ok(format!(
                "swan_std_math_rand_int({}, {})",
                c_args[0], c_args[1]
            )),
            ("strings", "trim") => Ok(format!("swan_std_strings_trim({})", c_args[0])),
            ("strings", "to_upper") => Ok(format!("swan_std_strings_to_upper({})", c_args[0])),
            ("strings", "to_lower") => Ok(format!("swan_std_strings_to_lower({})", c_args[0])),
            ("strings", "contains") => Ok(format!(
                "swan_std_strings_contains({}, {})",
                c_args[0], c_args[1]
            )),
            ("strings", "starts_with") => Ok(format!(
                "swan_std_strings_starts_with({}, {})",
                c_args[0], c_args[1]
            )),
            ("strings", "ends_with") => Ok(format!(
                "swan_std_strings_ends_with({}, {})",
                c_args[0], c_args[1]
            )),
            ("strings", "replace") => Ok(format!(
                "swan_std_strings_replace({}, {}, {})",
                c_args[0], c_args[1], c_args[2]
            )),
            ("strings", "split") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let stmp = self.next_tmp();
                let septmp = self.next_tmp();
                let _ = writeln!(
                    out,
                    "{}{} {} = {{ .len = 0, .cap = 0, .data = NULL }}; const char* {} = {}; const char* {} = {};",
                    ind, cty, tmp, stmp, c_args[0], septmp, c_args[1]
                );
                let _ = writeln!(
                    out,
                    "{}{{ size_t _sl = strlen({}); if (_sl == 0) {{ {}_push(&{}, {}); }} else {{ const char* _c = {}; const char* _h; while ((_h = strstr(_c, {})) != NULL) {{ size_t _n = (size_t)(_h - _c); char* _p = (char*)malloc(_n + 1); memcpy(_p, _c, _n); _p[_n] = '\\0'; {}_push(&{}, _p); _c = _h + _sl; }} {}_push(&{}, _c); }} }}",
                    ind, septmp, cty, tmp, stmp, stmp, septmp, cty, tmp, cty, tmp
                );
                Ok(tmp)
            }
            ("strings", "join") => {
                let arr_ty = self.tc.node_types[&args[0].id];
                let cty = self.c_type(arr_ty);
                let atmp = self.next_tmp();
                let septmp = self.next_tmp();
                let res = self.next_tmp();
                let _ = writeln!(
                    out,
                    "{}{} {} = {}; const char* {} = {}; const char* {} = \"\";",
                    ind, cty, atmp, c_args[0], septmp, c_args[1], res
                );
                let _ = writeln!(
                    out,
                    "{}for (int64_t _i = 0; _i < {}.len; _i++) {{ if (_i > 0) {} = swan_str_concat({}, {}); {} = swan_str_concat({}, {}.data[_i]); }}",
                    ind, atmp, res, res, septmp, res, res, atmp
                );
                Ok(res)
            }
            ("io", "read_line") => Ok("swan_std_io_read_line()".to_owned()),
            ("io", "read_int") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let opt_def = self.resolution.option_def.expect("Option");
                let vars = &self.tc.enum_variants[&opt_def];
                let some_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Some")
                    .unwrap_or(0);
                let none_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "None")
                    .unwrap_or(1);
                let _ = writeln!(
                    out,
                    "{}{} {} = {{0}}; {{ const char* _ln = swan_std_io_read_line(); int64_t _pv = 0; if (swan_try_parse_int(_ln, &_pv)) {{ {}.tag = {}; {}.data.v{}.f0 = _pv; }} else {{ {}.tag = {}; }} }}",
                    ind, cty, tmp, tmp, some_tag, tmp, some_tag, tmp, none_tag
                );
                Ok(tmp)
            }
            ("io", "read_float") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let opt_def = self.resolution.option_def.expect("Option");
                let vars = &self.tc.enum_variants[&opt_def];
                let some_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Some")
                    .unwrap_or(0);
                let none_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "None")
                    .unwrap_or(1);
                let _ = writeln!(
                    out,
                    "{}{} {} = {{0}}; {{ const char* _ln = swan_std_io_read_line(); double _pv = 0.0; if (swan_try_parse_float(_ln, &_pv)) {{ {}.tag = {}; {}.data.v{}.f0 = _pv; }} else {{ {}.tag = {}; }} }}",
                    ind, cty, tmp, tmp, some_tag, tmp, some_tag, tmp, none_tag
                );
                Ok(tmp)
            }
            ("io", "eprint") => Ok(format!("swan_std_io_eprint({})", c_args[0])),
            ("io", "write") => Ok(format!("swan_std_io_write({})", c_args[0])),
            ("io", "input") => Ok(format!("swan_std_io_input({})", c_args[0])),
            ("io", "input_int") => Ok(format!("swan_std_io_input_int({})", c_args[0])),
            ("io", "input_float") => Ok(format!("swan_std_io_input_float({})", c_args[0])),
            ("time", "now_ms") => Ok("swan_std_time_now_ms()".to_owned()),
            ("time", "sleep_ms") => {
                let _ = writeln!(out, "{}swan_std_time_sleep_ms({});", ind, c_args[0]);
                Ok("SWAN_UNIT".to_owned())
            }
            ("sync", "spawn") => {
                let tmp = self.next_tmp();
                let fnptr_c = self.c_type(self.tc.node_types[&args[0].id]);
                let _ = writeln!(out, "{}{} {} = {};", ind, fnptr_c, tmp, c_args[0]);
                Ok(format!("swan_std_sync_spawn({}.fn, {}.env)", tmp, tmp))
            }
            ("sync", "join") => Ok(format!("swan_std_sync_join({})", c_args[0])),
            ("sync", "chan_new") => Ok("swan_chan_new()".to_owned()),
            ("sync", "chan_send") => {
                let _ = writeln!(out, "{}swan_chan_send({}, {});", ind, c_args[0], c_args[1]);
                Ok("SWAN_UNIT".to_owned())
            }
            ("sync", "chan_recv") => Ok(format!("swan_chan_recv({})", c_args[0])),
            ("sync", "mutex_new") => Ok(format!("swan_mutex_new({})", c_args[0])),
            ("sync", "mutex_lock_get") => Ok(format!("swan_mutex_lock_get({})", c_args[0])),
            ("sync", "mutex_set_unlock") => {
                let _ = writeln!(
                    out,
                    "{}swan_mutex_set_unlock({}, {});",
                    ind, c_args[0], c_args[1]
                );
                Ok("SWAN_UNIT".to_owned())
            }
            ("mem", "box_new") => Ok(format!("swan_box_new({})", c_args[0])),
            ("mem", "box_get") => Ok(format!("swan_box_get({})", c_args[0])),
            ("mem", "box_set") => {
                let _ = writeln!(out, "{}swan_box_set({}, {});", ind, c_args[0], c_args[1]);
                Ok("SWAN_UNIT".to_owned())
            }
            ("mem", "box_free") => {
                let _ = writeln!(out, "{}swan_box_free({});", ind, c_args[0]);
                Ok("SWAN_UNIT".to_owned())
            }
            ("mem", "rc_new") => Ok(format!("swan_rc_new({})", c_args[0])),
            ("mem", "rc_clone") => Ok(format!("swan_rc_clone({})", c_args[0])),
            ("mem", "rc_get") => Ok(format!("swan_rc_get({})", c_args[0])),
            ("mem", "rc_count") => Ok(format!("swan_rc_count({})", c_args[0])),
            ("mem", "rc_drop") => {
                let _ = writeln!(out, "{}swan_rc_drop({});", ind, c_args[0]);
                Ok("SWAN_UNIT".to_owned())
            }
            ("collections", "map_new") => Ok("swan_map_new()".to_owned()),
            ("collections", "map_set") => {
                let _ = writeln!(
                    out,
                    "{}swan_map_set({}, {}, {});",
                    ind, c_args[0], c_args[1], c_args[2]
                );
                Ok("SWAN_UNIT".to_owned())
            }
            ("collections", "map_get") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let opt_def = self.resolution.option_def.expect("Option");
                let vars = &self.tc.enum_variants[&opt_def];
                let some_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Some")
                    .unwrap_or(0);
                let none_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "None")
                    .unwrap_or(1);
                let _ = writeln!(
                    out,
                    "{}{} {} = {{0}}; {{ int64_t _mv = 0; if (swan_map_try_get({}, {}, &_mv)) {{ {}.tag = {}; {}.data.v{}.f0 = _mv; }} else {{ {}.tag = {}; }} }}",
                    ind,
                    cty,
                    tmp,
                    c_args[0],
                    c_args[1],
                    tmp,
                    some_tag,
                    tmp,
                    some_tag,
                    tmp,
                    none_tag
                );
                Ok(tmp)
            }
            ("collections", "map_has") => Ok(format!("swan_map_has({}, {})", c_args[0], c_args[1])),
            ("collections", "map_remove") => {
                Ok(format!("swan_map_remove({}, {})", c_args[0], c_args[1]))
            }
            ("collections", "map_len") => Ok(format!("swan_map_len({})", c_args[0])),
            ("collections", "map_keys") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let _ = writeln!(
                    out,
                    "{}{} {} = {{0}}; {{ swan_map_t* _m = (swan_map_t*)(intptr_t)({}); for (size_t _i = 0; _i < _m->len; _i++) {}_push(&{}, _m->items[_i].key); if ({}.len > 1) qsort({}.data, (size_t){}.len, sizeof(const char*), swan_cmp_cstr); }}",
                    ind, cty, tmp, c_args[0], cty, tmp, tmp, tmp, tmp
                );
                Ok(tmp)
            }
            ("fs", "create_dir") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let res_def = self.resolution.result_def.expect("Result");
                let vars = &self.tc.enum_variants[&res_def];
                let ok_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Ok")
                    .unwrap_or(0);
                let err_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Err")
                    .unwrap_or(1);
                let _ = writeln!(
                    out,
                    "{}{} {} = {{0}}; {{ int _rc = \n#ifdef _WIN32\n_mkdir({})\n#else\nmkdir({}, 0755)\n#endif\n; if (_rc == 0 || errno == EEXIST) {{ {}.tag = {}; {}.data.v{}.f0 = SWAN_UNIT; }} else {{ {}.tag = {}; {}.data.v{}.f0 = \"create_dir failed\"; }} }}",
                    ind,
                    cty,
                    tmp,
                    c_args[0],
                    c_args[0],
                    tmp,
                    ok_tag,
                    tmp,
                    ok_tag,
                    tmp,
                    err_tag,
                    tmp,
                    err_tag
                );
                Ok(tmp)
            }
            ("fs", "remove_file") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let res_def = self.resolution.result_def.expect("Result");
                let vars = &self.tc.enum_variants[&res_def];
                let ok_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Ok")
                    .unwrap_or(0);
                let err_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Err")
                    .unwrap_or(1);
                let _ = writeln!(
                    out,
                    "{}{} {} = {{0}}; if (remove({}) == 0) {{ {}.tag = {}; {}.data.v{}.f0 = SWAN_UNIT; }} else {{ {}.tag = {}; {}.data.v{}.f0 = \"remove_file failed\"; }}",
                    ind, cty, tmp, c_args[0], tmp, ok_tag, tmp, ok_tag, tmp, err_tag, tmp, err_tag
                );
                Ok(tmp)
            }
            ("env", "current_dir") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let res_def = self.resolution.result_def.expect("Result");
                let vars = &self.tc.enum_variants[&res_def];
                let ok_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Ok")
                    .unwrap_or(0);
                let err_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Err")
                    .unwrap_or(1);
                let _ = writeln!(
                    out,
                    "{}{} {} = {{0}}; {{ char* _cw = (char*)malloc(4096); if (\n#ifdef _WIN32\n_getcwd(_cw, 4096)\n#else\ngetcwd(_cw, 4096)\n#endif\n != NULL) {{ {}.tag = {}; {}.data.v{}.f0 = _cw; }} else {{ free(_cw); {}.tag = {}; {}.data.v{}.f0 = \"current_dir failed\"; }} }}",
                    ind, cty, tmp, tmp, ok_tag, tmp, ok_tag, tmp, err_tag, tmp, err_tag
                );
                Ok(tmp)
            }
            ("process", "exec") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let res_def = self.resolution.result_def.expect("Result");
                let vars = &self.tc.enum_variants[&res_def];
                let ok_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Ok")
                    .unwrap_or(0);
                let err_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Err")
                    .unwrap_or(1);
                let _ = writeln!(
                    out,
                    "{}{} {} = {{0}}; {{ int _rc = system({}); if (_rc != -1) {{ {}.tag = {}; {}.data.v{}.f0 = (int64_t)_rc; }} else {{ {}.tag = {}; {}.data.v{}.f0 = \"exec failed\"; }} }}",
                    ind, cty, tmp, c_args[0], tmp, ok_tag, tmp, ok_tag, tmp, err_tag, tmp, err_tag
                );
                Ok(tmp)
            }
            ("net", "tcp_listen") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let res_def = self.resolution.result_def.expect("Result");
                let vars = &self.tc.enum_variants[&res_def];
                let ok_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Ok")
                    .unwrap_or(0);
                let err_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Err")
                    .unwrap_or(1);
                let _ = writeln!(
                    out,
                    "{}{} {} = {{0}}; {{ int64_t _fd = swan_tcp_listen({}, {}); if (_fd >= 0) {{ {}.tag = {}; {}.data.v{}.f0 = _fd; }} else {{ {}.tag = {}; {}.data.v{}.f0 = \"tcp_listen failed\"; }} }}",
                    ind,
                    cty,
                    tmp,
                    c_args[0],
                    c_args[1],
                    tmp,
                    ok_tag,
                    tmp,
                    ok_tag,
                    tmp,
                    err_tag,
                    tmp,
                    err_tag
                );
                Ok(tmp)
            }
            ("net", "tcp_accept") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let res_def = self.resolution.result_def.expect("Result");
                let vars = &self.tc.enum_variants[&res_def];
                let ok_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Ok")
                    .unwrap_or(0);
                let err_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Err")
                    .unwrap_or(1);
                let _ = writeln!(
                    out,
                    "{}{} {} = {{0}}; {{ int64_t _fd = swan_tcp_accept({}); if (_fd >= 0) {{ {}.tag = {}; {}.data.v{}.f0 = _fd; }} else {{ {}.tag = {}; {}.data.v{}.f0 = \"tcp_accept failed\"; }} }}",
                    ind, cty, tmp, c_args[0], tmp, ok_tag, tmp, ok_tag, tmp, err_tag, tmp, err_tag
                );
                Ok(tmp)
            }
            ("net", "tcp_connect") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let res_def = self.resolution.result_def.expect("Result");
                let vars = &self.tc.enum_variants[&res_def];
                let ok_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Ok")
                    .unwrap_or(0);
                let err_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Err")
                    .unwrap_or(1);
                let _ = writeln!(
                    out,
                    "{}{} {} = {{0}}; {{ int64_t _fd = swan_tcp_connect({}, {}); if (_fd >= 0) {{ {}.tag = {}; {}.data.v{}.f0 = _fd; }} else {{ {}.tag = {}; {}.data.v{}.f0 = \"tcp_connect failed\"; }} }}",
                    ind,
                    cty,
                    tmp,
                    c_args[0],
                    c_args[1],
                    tmp,
                    ok_tag,
                    tmp,
                    ok_tag,
                    tmp,
                    err_tag,
                    tmp,
                    err_tag
                );
                Ok(tmp)
            }
            ("net", "tcp_write") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let res_def = self.resolution.result_def.expect("Result");
                let vars = &self.tc.enum_variants[&res_def];
                let ok_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Ok")
                    .unwrap_or(0);
                let err_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Err")
                    .unwrap_or(1);
                let _ = writeln!(
                    out,
                    "{}{} {} = {{0}}; {{ int64_t _wn = swan_tcp_write({}, {}); if (_wn >= 0) {{ {}.tag = {}; {}.data.v{}.f0 = _wn; }} else {{ {}.tag = {}; {}.data.v{}.f0 = \"tcp_write failed\"; }} }}",
                    ind,
                    cty,
                    tmp,
                    c_args[0],
                    c_args[1],
                    tmp,
                    ok_tag,
                    tmp,
                    ok_tag,
                    tmp,
                    err_tag,
                    tmp,
                    err_tag
                );
                Ok(tmp)
            }
            ("net", "tcp_read") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let res_def = self.resolution.result_def.expect("Result");
                let vars = &self.tc.enum_variants[&res_def];
                let ok_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Ok")
                    .unwrap_or(0);
                let err_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Err")
                    .unwrap_or(1);
                let _ = writeln!(
                    out,
                    "{}{} {} = {{0}}; {{ const char* _rb = swan_tcp_read({}, {}); if (_rb != NULL) {{ {}.tag = {}; {}.data.v{}.f0 = _rb; }} else {{ {}.tag = {}; {}.data.v{}.f0 = \"tcp_read failed\"; }} }}",
                    ind,
                    cty,
                    tmp,
                    c_args[0],
                    c_args[1],
                    tmp,
                    ok_tag,
                    tmp,
                    ok_tag,
                    tmp,
                    err_tag,
                    tmp,
                    err_tag
                );
                Ok(tmp)
            }
            ("net", "tcp_close") => {
                let _ = writeln!(out, "{}swan_tcp_close({});", ind, c_args[0]);
                Ok("SWAN_UNIT".to_owned())
            }
            ("fs", "exists") => Ok(format!("swan_std_fs_exists({})", c_args[0])),
            ("fs", "read_file") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let res_def = self.resolution.result_def.expect("Result");
                let vars = &self.tc.enum_variants[&res_def];
                let ok_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Ok")
                    .unwrap_or(0);
                let err_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Err")
                    .unwrap_or(1);
                let _ = writeln!(
                    out,
                    "{}{} {} = {{0}}; {{ FILE* _f = fopen({}, \"rb\"); if (!_f) {{ {}.tag = {}; {}.data.v{}.f0 = \"failed to open file\"; }} else {{ fseek(_f, 0, SEEK_END); long _sz = ftell(_f); rewind(_f); char* _b = (char*)malloc((size_t)_sz + 1); size_t _rd = fread(_b, 1, (size_t)_sz, _f); _b[_rd] = '\\0'; fclose(_f); {}.tag = {}; {}.data.v{}.f0 = _b; }} }}",
                    ind, cty, tmp, c_args[0], tmp, err_tag, tmp, err_tag, tmp, ok_tag, tmp, ok_tag
                );
                Ok(tmp)
            }
            ("fs", "write_file") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let res_def = self.resolution.result_def.expect("Result");
                let vars = &self.tc.enum_variants[&res_def];
                let ok_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Ok")
                    .unwrap_or(0);
                let err_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Err")
                    .unwrap_or(1);
                let _ = writeln!(
                    out,
                    "{}{} {} = {{0}}; {{ FILE* _f = fopen({}, \"wb\"); if (!_f) {{ {}.tag = {}; {}.data.v{}.f0 = \"failed to write file\"; }} else {{ fputs({}, _f); fclose(_f); {}.tag = {}; {}.data.v{}.f0 = SWAN_UNIT; }} }}",
                    ind,
                    cty,
                    tmp,
                    c_args[0],
                    tmp,
                    err_tag,
                    tmp,
                    err_tag,
                    c_args[1],
                    tmp,
                    ok_tag,
                    tmp,
                    ok_tag
                );
                Ok(tmp)
            }
            ("env", "args") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let _ = writeln!(
                    out,
                    "{}{} {} = {{ .len = 0, .cap = 0, .data = NULL }}; for (int _i = 0; _i < swan_argc; _i++) {{ {}_push(&{}, swan_argv[_i]); }}",
                    ind, cty, tmp, cty, tmp
                );
                Ok(tmp)
            }
            ("env", "var") => {
                let res_ty = self.tc.node_types[&call_expr.id];
                let cty = self.c_type(res_ty);
                let tmp = self.next_tmp();
                let opt_def = self.resolution.option_def.expect("Option");
                let vars = &self.tc.enum_variants[&opt_def];
                let some_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "Some")
                    .unwrap_or(0);
                let none_tag = vars
                    .iter()
                    .position(|(n, _, _)| self.sym(*n) == "None")
                    .unwrap_or(1);
                let _ = writeln!(
                    out,
                    "{}{} {} = {{0}}; {{ const char* _ev = getenv({}); if (_ev) {{ {}.tag = {}; {}.data.v{}.f0 = _ev; }} else {{ {}.tag = {}; }} }}",
                    ind, cty, tmp, c_args[0], tmp, some_tag, tmp, some_tag, tmp, none_tag
                );
                Ok(tmp)
            }
            _ => Err(format!(
                "error: unsupported std builtin `{}.{}`\n",
                sig.module, sig.name
            )),
        }
    }

    fn emit_pipe(
        &mut self,
        lhs: &Expr,
        rhs: &Expr,
        out: &mut String,
        depth: usize,
    ) -> Result<String, String> {
        let ind = Self::indent_str(depth);
        let lv = self.emit_expr(lhs, out, depth)?;
        if let ExprKind::Call { callee, args } = &rhs.kind {
            if let ExprKind::Var(_) = callee.kind {
                let def_id = self.resolution.node_to_def[&callee.id];
                let mut c_args = vec![lv];
                for a in args {
                    c_args.push(self.emit_expr(a, out, depth)?);
                }
                let cname = if !self
                    .tc
                    .generic_params
                    .get(&def_id)
                    .map(|g| g.is_empty())
                    .unwrap_or(true)
                {
                    let mut call_subst = HashMap::new();
                    if let Some(&gen_ty) = self.tc.def_types.get(&def_id)
                        && let Type::Function {
                            params: gparams,
                            ret: gret,
                        } = self.tc.types.get(gen_ty).clone()
                    {
                        if let Some(&first_gp) = gparams.first() {
                            self.unify_subst(
                                first_gp,
                                self.tc.node_types[&lhs.id],
                                &mut call_subst,
                            );
                        }
                        for (gp, a) in gparams.iter().skip(1).zip(args.iter()) {
                            self.unify_subst(*gp, self.tc.node_types[&a.id], &mut call_subst);
                        }
                        self.unify_subst(gret, self.tc.node_types[&rhs.id], &mut call_subst);
                    }
                    self.ensure_mono_fn(def_id, &call_subst)?
                } else {
                    self.fn_c_name(def_id)
                };
                return Ok(format!("{}({})", cname, c_args.join(", ")));
            }
        } else if let ExprKind::Var(_) = rhs.kind {
            let def_id = self.resolution.node_to_def[&rhs.id];
            if self.resolution.def(def_id).kind == DefKind::Function {
                let cname = if !self
                    .tc
                    .generic_params
                    .get(&def_id)
                    .map(|g| g.is_empty())
                    .unwrap_or(true)
                {
                    let mut call_subst = HashMap::new();
                    if let Some(&gen_ty) = self.tc.def_types.get(&def_id)
                        && let Type::Function {
                            params: gparams,
                            ret: gret,
                        } = self.tc.types.get(gen_ty).clone()
                    {
                        if let Some(&first_gp) = gparams.first() {
                            self.unify_subst(
                                first_gp,
                                self.tc.node_types[&lhs.id],
                                &mut call_subst,
                            );
                        }
                        self.unify_subst(gret, self.tc.node_types[&rhs.id], &mut call_subst);
                    }
                    self.ensure_mono_fn(def_id, &call_subst)?
                } else {
                    self.fn_c_name(def_id)
                };
                return Ok(format!("{}({})", cname, lv));
            }
        }
        let rty = self.tc.node_types[&rhs.id];
        if let Type::Function { .. } = self.effective_type(rty) {
            let cty = self.c_type(rty);
            let rv = self.emit_expr(rhs, out, depth)?;
            let fn_tmp = self.next_tmp();
            let _ = writeln!(out, "{}{} {} = {};", ind, cty, fn_tmp, rv);
            return Ok(format!("{}.fn({}.env, {})", fn_tmp, fn_tmp, lv));
        }
        Err("error: unsupported pipeline target in native C codegen\n".to_owned())
    }

    fn pattern_cond(&self, pat: &Pattern, scr_tmp: &str, scr_ty: TypeId) -> String {
        match pat {
            Pattern::Wildcard(_) => "1".to_owned(),
            Pattern::Binding { id, .. } => {
                if let Some(&def_id) = self.resolution.node_to_def.get(id)
                    && self.resolution.def(def_id).kind == DefKind::EnumVariant
                    && let Type::Applied { base, .. } = self.tc.types.get(scr_ty)
                {
                    let tag = self.tc.enum_variants[base]
                        .iter()
                        .position(|(_, vd, _)| *vd == def_id)
                        .unwrap_or(0);
                    return format!("{}.tag == {}", scr_tmp, tag);
                }
                "1".to_owned()
            }
            Pattern::Literal(lit, _) => match lit {
                Literal::Int(v) => format!("{} == {}LL", scr_tmp, v),
                Literal::Bool(b) => format!("{} == {}", scr_tmp, b),
                Literal::String(s) => format!("strcmp({}, {}) == 0", scr_tmp, c_string_lit(s)),
                _ => "1".to_owned(),
            },
            Pattern::Constructor { id, .. } | Pattern::EnumVariant { id, .. } => {
                let var_def = self.resolution.node_to_def[id];
                let enum_def = match self.tc.types.get(scr_ty) {
                    Type::Enum(d) | Type::Applied { base: d, .. } => *d,
                    _ => return "0".to_owned(),
                };
                let tag = self.tc.enum_variants[&enum_def]
                    .iter()
                    .position(|(_, vd, _)| *vd == var_def)
                    .unwrap_or(0);
                format!("{}.tag == {}", scr_tmp, tag)
            }
        }
    }

    fn emit_pattern_bindings(
        &mut self,
        pat: &Pattern,
        scr_tmp: &str,
        scr_ty: TypeId,
        out: &mut String,
        depth: usize,
    ) {
        let ind = Self::indent_str(depth);
        match pat {
            Pattern::Binding { id, .. } => {
                if let Some(&def_id) = self.resolution.node_to_def.get(id)
                    && self.resolution.def(def_id).kind != DefKind::EnumVariant
                {
                    let ty = self.tc.def_types[&def_id];
                    let cty = self.c_type(ty);
                    let _ = writeln!(
                        out,
                        "{}{} {} = {};",
                        ind,
                        cty,
                        self.var_c_name(def_id),
                        scr_tmp
                    );
                }
            }
            Pattern::Constructor { id, bindings, .. }
            | Pattern::EnumVariant { id, bindings, .. } => {
                let var_def = self.resolution.node_to_def[id];
                let enum_def = match self.tc.types.get(scr_ty) {
                    Type::Enum(d) | Type::Applied { base: d, .. } => *d,
                    _ => return,
                };
                let tag = self.tc.enum_variants[&enum_def]
                    .iter()
                    .position(|(_, vd, _)| *vd == var_def)
                    .unwrap_or(0);
                for (fidx, sub) in bindings.iter().enumerate() {
                    if let Pattern::Binding { id: b_id, .. } = sub
                        && let Some(&def_id) = self.resolution.node_to_def.get(b_id)
                    {
                        let ty = self.tc.def_types[&def_id];
                        let cty = self.c_type(ty);
                        let _ = writeln!(
                            out,
                            "{}{} {} = {}.data.v{}.f{};",
                            ind,
                            cty,
                            self.var_c_name(def_id),
                            scr_tmp,
                            tag,
                            fidx
                        );
                    }
                }
            }
            _ => {}
        }
    }

    fn collect_closure_captures(&self, params: &[ClosureParam], body: &Expr) -> Vec<DefId> {
        let mut bound = HashSet::new();
        for p in params {
            bound.insert(self.resolution.node_to_def[&p.id]);
        }
        let mut captures = Vec::new();
        let mut seen = HashSet::new();
        self.walk_expr_captures(body, &mut bound, &mut seen, &mut captures);
        captures
    }

    fn walk_expr_captures(
        &self,
        expr: &Expr,
        bound: &mut HashSet<DefId>,
        seen: &mut HashSet<DefId>,
        captures: &mut Vec<DefId>,
    ) {
        match &expr.kind {
            ExprKind::Literal(_) => {}
            ExprKind::Var(_) => {
                if let Some(&def_id) = self.resolution.node_to_def.get(&expr.id)
                    && matches!(
                        self.resolution.def(def_id).kind,
                        DefKind::Local { .. } | DefKind::Param { .. }
                    )
                    && !bound.contains(&def_id)
                    && seen.insert(def_id)
                {
                    captures.push(def_id);
                }
            }
            ExprKind::StringInterp(parts) => {
                for p in parts {
                    if let InterpPart::Expr(e) = p {
                        self.walk_expr_captures(e, bound, seen, captures);
                    }
                }
            }
            ExprKind::Unary { expr: inner, .. }
            | ExprKind::Cast { expr: inner, .. }
            | ExprKind::Try(inner) => {
                self.walk_expr_captures(inner, bound, seen, captures);
            }
            ExprKind::Binary { lhs, rhs, .. } | ExprKind::Pipe { lhs, rhs } => {
                self.walk_expr_captures(lhs, bound, seen, captures);
                self.walk_expr_captures(rhs, bound, seen, captures);
            }
            ExprKind::Assign { target, value, .. } => {
                self.walk_expr_captures(target, bound, seen, captures);
                self.walk_expr_captures(value, bound, seen, captures);
            }
            ExprKind::ArrayLit(elems) | ExprKind::TupleLit(elems) | ExprKind::SetLit(elems) => {
                for e in elems {
                    self.walk_expr_captures(e, bound, seen, captures);
                }
            }
            ExprKind::MapLit(pairs) => {
                for (k, v) in pairs {
                    self.walk_expr_captures(k, bound, seen, captures);
                    self.walk_expr_captures(v, bound, seen, captures);
                }
            }
            ExprKind::Index { target, index } => {
                self.walk_expr_captures(target, bound, seen, captures);
                self.walk_expr_captures(index, bound, seen, captures);
            }
            ExprKind::TupleIndex { target, .. } | ExprKind::FieldAccess { object: target, .. } => {
                self.walk_expr_captures(target, bound, seen, captures);
            }
            ExprKind::StructLit { fields, .. } => {
                for f in fields {
                    self.walk_expr_captures(&f.value, bound, seen, captures);
                }
            }
            ExprKind::Call { callee, args } => {
                self.walk_expr_captures(callee, bound, seen, captures);
                for a in args {
                    self.walk_expr_captures(a, bound, seen, captures);
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.walk_expr_captures(cond, bound, seen, captures);
                self.walk_block_captures(then_block, bound, seen, captures);
                if let Some(eb) = else_branch {
                    match eb {
                        ElseBranch::Block(b) => self.walk_block_captures(b, bound, seen, captures),
                        ElseBranch::If(e) => self.walk_expr_captures(e, bound, seen, captures),
                    }
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.walk_expr_captures(scrutinee, bound, seen, captures);
                for arm in arms {
                    Self::collect_pattern_defs(&arm.pattern, self.resolution, bound);
                    self.walk_expr_captures(&arm.body, bound, seen, captures);
                }
            }
            ExprKind::IfLet {
                pattern,
                expr: scrutinee,
                then_block,
                else_branch,
            } => {
                self.walk_expr_captures(scrutinee, bound, seen, captures);
                Self::collect_pattern_defs(pattern, self.resolution, bound);
                self.walk_block_captures(then_block, bound, seen, captures);
                if let Some(eb) = else_branch {
                    match eb {
                        ElseBranch::Block(b) => self.walk_block_captures(b, bound, seen, captures),
                        ElseBranch::If(e) => self.walk_expr_captures(e, bound, seen, captures),
                    }
                }
            }
            ExprKind::Unsafe(b) | ExprKind::Async(b) | ExprKind::Block(b) => {
                self.walk_block_captures(b, bound, seen, captures)
            }
            ExprKind::Await(inner) => self.walk_expr_captures(inner, bound, seen, captures),
            ExprKind::Closure {
                params: inner_params,
                body: inner_body,
            } => {
                for p in inner_params {
                    bound.insert(self.resolution.node_to_def[&p.id]);
                }
                self.walk_expr_captures(inner_body, bound, seen, captures);
            }
        }
    }

    fn walk_block_captures(
        &self,
        block: &Block,
        bound: &mut HashSet<DefId>,
        seen: &mut HashSet<DefId>,
        captures: &mut Vec<DefId>,
    ) {
        for stmt in &block.stmts {
            match stmt {
                Stmt::VarDecl { id, init, .. } => {
                    self.walk_expr_captures(init, bound, seen, captures);
                    bound.insert(self.resolution.node_to_def[id]);
                }
                Stmt::TupleDecl { bindings, init, .. } => {
                    self.walk_expr_captures(init, bound, seen, captures);
                    for b in bindings {
                        bound.insert(self.resolution.node_to_def[&b.id]);
                    }
                }
                Stmt::Return { value, .. } => {
                    if let Some(v) = value {
                        self.walk_expr_captures(v, bound, seen, captures);
                    }
                }
                Stmt::Break { .. } | Stmt::Continue { .. } => {}
                Stmt::While { cond, body, .. } => {
                    self.walk_expr_captures(cond, bound, seen, captures);
                    self.walk_block_captures(body, bound, seen, captures);
                }
                Stmt::Loop { body, .. } => {
                    self.walk_block_captures(body, bound, seen, captures);
                }
                Stmt::For {
                    var_id, iter, body, ..
                } => {
                    self.walk_expr_captures(iter, bound, seen, captures);
                    bound.insert(self.resolution.node_to_def[var_id]);
                    self.walk_block_captures(body, bound, seen, captures);
                }
                Stmt::Expr { expr, .. } => {
                    self.walk_expr_captures(expr, bound, seen, captures);
                }
                Stmt::FnDecl { .. } => {}
            }
        }
        if let Some(tail) = &block.tail {
            self.walk_expr_captures(tail, bound, seen, captures);
        }
    }

    fn collect_pattern_defs(pat: &Pattern, res: &ResolutionMap, bound: &mut HashSet<DefId>) {
        match pat {
            Pattern::Binding { id, .. } => {
                bound.insert(res.node_to_def[id]);
            }
            Pattern::Constructor { bindings, .. } | Pattern::EnumVariant { bindings, .. } => {
                for b in bindings {
                    Self::collect_pattern_defs(b, res, bound);
                }
            }
            Pattern::Wildcard(_) | Pattern::Literal(_, _) => {}
        }
    }
}

fn assign_op_str(op: AssignOp) -> &'static str {
    match op {
        AssignOp::Assign => "=",
        AssignOp::AddAssign => "+=",
        AssignOp::SubAssign => "-=",
        AssignOp::MulAssign => "*=",
        AssignOp::DivAssign => "/=",
        AssignOp::RemAssign => "%=",
    }
}

/// Checked-arithmetic helper for compound assignment on `Int` targets,
/// mirroring interpreter overflow trapping. `None` for plain `=`.
fn checked_assign_fn(op: AssignOp) -> Option<&'static str> {
    match op {
        AssignOp::Assign => None,
        AssignOp::AddAssign => Some("swan_add_i64"),
        AssignOp::SubAssign => Some("swan_sub_i64"),
        AssignOp::MulAssign => Some("swan_mul_i64"),
        AssignOp::DivAssign => Some("swan_div_i64"),
        AssignOp::RemAssign => Some("swan_rem_i64"),
    }
}

fn c_string_lit(s: &str) -> String {
    let mut out = String::from("\"");
    for b in s.bytes() {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(b as char),
            other => {
                let _ = write!(out, "\\x{:02x}", other);
            }
        }
    }
    out.push('"');
    out
}
