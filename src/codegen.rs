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
        cmd.arg("-O0");
    }
    cmd.arg("-w").arg(&c_path).arg("-o").arg(out_exe);
    if !cfg!(windows) {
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
        mut_params: HashSet::new(),
        emitted_types: HashSet::new(),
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
    mut_params: HashSet<DefId>,
    emitted_types: HashSet<String>,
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

    fn sym(&self, s: Symbol) -> &str {
        self.interner.resolve(s)
    }

    fn c_type(&mut self, ty_id: TypeId) -> String {
        match self.tc.types.get(ty_id).clone() {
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
                let cname = format!(
                    "swan_app_{}_{}",
                    base.0,
                    args.iter()
                        .map(|a| a.0.to_string())
                        .collect::<Vec<_>>()
                        .join("_")
                );
                self.ensure_applied_enum_def(&cname, base, &args);
                cname
            }
            Type::Array(elem) => {
                let cname = format!("swan_arr_{}", elem.0);
                self.ensure_array_def(&cname, elem);
                cname
            }
            Type::Tuple(elems) => {
                let cname = format!(
                    "swan_tup_{}",
                    elems
                        .iter()
                        .map(|e| e.0.to_string())
                        .collect::<Vec<_>>()
                        .join("_")
                );
                self.ensure_tuple_def(&cname, &elems);
                cname
            }
            Type::Function { .. } => "void*".to_owned(),
            Type::TypeParam(_) => "int64_t".to_owned(),
        }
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
        let mut subst = HashMap::new();
        if let Some(gps) = self.tc.generic_params.get(&base) {
            for (gp, arg) in gps.iter().zip(args.iter()) {
                subst.insert(*gp, *arg);
            }
        }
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
                    let sub_ty = self.subst_ty(*fty, &subst);
                    let fc = self.c_type(sub_ty);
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

    fn subst_ty(&self, ty: TypeId, subst: &HashMap<Symbol, TypeId>) -> TypeId {
        match self.tc.types.get(ty) {
            Type::TypeParam(sym) => subst.get(sym).copied().unwrap_or(ty),
            _ => ty,
        }
    }

    fn fn_c_name(&self, def_id: DefId) -> String {
        format!("swan_fn_{}", def_id.0)
    }

    fn var_c_name(&self, def_id: DefId) -> String {
        format!("_sw_v{}", def_id.0)
    }

    fn generate(&mut self, program: &Program) -> Result<(), String> {
        self.out.push_str(
            "#include <stdio.h>\n\
             #include <stdlib.h>\n\
             #include <stdint.h>\n\
             #include <stdbool.h>\n\
             #include <string.h>\n\
             #include <inttypes.h>\n\
             #include <math.h>\n\
             #include <ctype.h>\n\n\
             static int swan_argc = 0;\n\
             static char** swan_argv = NULL;\n\n\
             typedef struct { char _u; } swan_unit_t;\n\
             static const swan_unit_t SWAN_UNIT = {0};\n\
             typedef struct { int64_t start; int64_t end; bool inclusive; } swan_range_t;\n\n\
             static inline int64_t swan_div_i64(int64_t a, int64_t b) {\n\
                 if (b == 0) { fprintf(stderr, \"runtime error: division by zero\\n\"); exit(1); }\n\
                 return a / b;\n\
             }\n\
             static inline int64_t swan_rem_i64(int64_t a, int64_t b) {\n\
                 if (b == 0) { fprintf(stderr, \"runtime error: remainder by zero\\n\"); exit(1); }\n\
                 return a % b;\n\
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
             static inline const char* swan_str_concat(const char* a, const char* b) {\n\
                 size_t la = strlen(a), lb = strlen(b);\n\
                 char* r = (char*)malloc(la + lb + 1);\n\
                 memcpy(r, a, la); memcpy(r + la, b, lb); r[la + lb] = '\\0';\n\
                 return r;\n\
             }\n\
             static inline int64_t swan_std_math_abs(int64_t x) { return x < 0 ? -x : x; }\n\
             static inline int64_t swan_std_math_min(int64_t a, int64_t b) { return a < b ? a : b; }\n\
             static inline int64_t swan_std_math_max(int64_t a, int64_t b) { return a > b ? a : b; }\n\
             static inline int64_t swan_std_math_clamp(int64_t x, int64_t lo, int64_t hi) { return x < lo ? lo : (x > hi ? hi : x); }\n\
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
             static inline bool swan_std_fs_exists(const char* p) { FILE* f = fopen(p, \"rb\"); if (f) { fclose(f); return true; } return false; }\n\n",
        );

        // Emit user structs and enums
        for item in &program.items {
            match item {
                Item::Struct(s) => self.emit_struct_def(s),
                Item::Enum(e) => self.emit_enum_def(e),
                _ => {}
            }
        }

        // Emit function prototypes and bodies
        for item in &program.items {
            match item {
                Item::Function(f) => {
                    if f.generic_params.is_empty() {
                        self.emit_fn(f, None)?;
                    }
                }
                Item::Impl(imp) => {
                    let target_def = self.resolution.node_to_def[&imp.id];
                    for m in &imp.methods {
                        self.emit_fn(m, Some(target_def))?;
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

        self.out.push_str(&self.type_defs);
        self.out.push('\n');
        self.out.push_str(&self.fn_decls);
        self.out.push('\n');
        self.out.push_str(&self.fn_defs);

        if let Some(&main_def) = self.resolution.functions_by_name.get(&self.main_sym) {
            let _ = writeln!(
                self.out,
                "\nint main(int argc, char** argv) {{\n    swan_argc = argc;\n    swan_argv = argv;\n    {}();\n    return 0;\n}}",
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
        let fn_ty = self.tc.def_types[&fn_def];
        let Type::Function { params: ptys, ret } = self.tc.types.get(fn_ty).clone() else {
            return Ok(());
        };
        let ret_c = self.c_type(ret);
        let cname = self.fn_c_name(fn_def);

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
        let tail_expr = self.emit_block(&f.body, &mut body_out, 1)?;
        if ret != self.tc.types.unit && ret != self.tc.types.never {
            if let Some(val) = tail_expr {
                let _ = writeln!(body_out, "    return {};", val);
            }
        } else {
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
        for stmt in &block.stmts {
            self.emit_stmt(stmt, out, depth)?;
        }
        if let Some(tail) = &block.tail {
            let val = self.emit_expr(tail, out, depth)?;
            Ok(Some(val))
        } else {
            Ok(None)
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
                    _ => {}
                }
            }
            Stmt::Expr { expr, .. } => {
                let val = self.emit_expr(expr, out, depth)?;
                let _ = writeln!(out, "{}(void)({});", ind, val);
            }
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
                            match self.tc.types.get(ety) {
                                Type::Int => format!("swan_fmt_int({})", val),
                                Type::Float => format!("swan_fmt_float({})", val),
                                Type::Bool => format!("swan_fmt_bool({})", val),
                                Type::Char => format!("swan_fmt_char({})", val),
                                Type::String => val,
                                Type::Unit => "\"()\"".to_owned(),
                                _ => "\"<value>\"".to_owned(),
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
            ExprKind::Unary { op, expr: inner } => {
                let v = self.emit_expr(inner, out, depth)?;
                Ok(match op {
                    UnaryOp::Neg => format!("(-({}))", v),
                    UnaryOp::Not => format!("(!({}))", v),
                })
            }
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
                if let ExprKind::Index {
                    target: arr,
                    index,
                } = &target.kind
                {
                    let arr_lval = self.emit_lvalue(arr, out, depth)?;
                    let idx_v = self.emit_expr(index, out, depth)?;
                    let _ = writeln!(
                        out,
                        "{}if (({}) < 0 || ({}) >= ({}).len) {{ fprintf(stderr, \"panic: index out of bounds\\n\"); exit(1); }}",
                        ind, idx_v, idx_v, arr_lval
                    );
                    let op_str = assign_op_str(*op);
                    let _ = writeln!(
                        out,
                        "{}({}).data[{}] {} {};",
                        ind, arr_lval, idx_v, op_str, val
                    );
                } else {
                    let lhs = self.emit_lvalue(target, out, depth)?;
                    let op_str = assign_op_str(*op);
                    let _ = writeln!(out, "{}{} {} {};", ind, lhs, op_str, val);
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
                Ok(format!("({}).{}", ov, self.sym(*field)))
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
            ExprKind::Try(inner) => {
                let inner_ty = self.tc.node_types[&inner.id];
                let inner_cty = self.c_type(inner_ty);
                let iv = self.emit_expr(inner, out, depth)?;
                let tmp = self.next_tmp();
                let _ = writeln!(out, "{}{} {} = {};", ind, inner_cty, tmp, iv);
                // Ok / Some is tag 0 or variant index; check variant index for Err / None
                let (ok_tag, err_tag) = if let Type::Applied { base, .. } = self.tc.types.get(inner_ty) {
                    let vars = &self.tc.enum_variants[base];
                    let ok = vars
                        .iter()
                        .position(|(n, _, _)| matches!(self.sym(*n), "Ok" | "Some"))
                        .unwrap_or(0);
                    let err = vars
                        .iter()
                        .position(|(n, _, _)| matches!(self.sym(*n), "Err" | "None"))
                        .unwrap_or(1);
                    (ok, err)
                } else {
                    (0, 1)
                };
                let _ = writeln!(
                    out,
                    "{}if ({}.tag == {}) {{ return {}; }}",
                    ind, tmp, err_tag, tmp
                );
                Ok(format!("{}.data.v{}.f0", tmp, ok_tag))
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
            ExprKind::Closure { .. } => Err("error: closures are not yet supported by native C codegen; use `swan run` interpreter\n".to_owned()),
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
                    match self.tc.types.get(aty) {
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
                            let _ = writeln!(out, "{}printf(\"<value>\\n\");", ind);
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
                    return Ok(format!("{}({})", self.fn_c_name(def_id), c_args.join(", ")));
                }
                _ => {}
            }
        }

        if let ExprKind::FieldAccess { object, field, .. } = &callee.kind {
            if let ExprKind::Var(_) = object.kind
                && let Some(&obj_def) = self.resolution.node_to_def.get(&object.id)
            {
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
                (Type::Array(_), "len") => {
                    let ov = self.emit_expr(object, out, depth)?;
                    return Ok(format!("({}).len", ov));
                }
                (Type::String, "len") => {
                    let ov = self.emit_expr(object, out, depth)?;
                    return Ok(format!("((int64_t)strlen({}))", ov));
                }
                (Type::Array(_), "push") => {
                    let acty = self.c_type(obj_ty);
                    let olv = self.emit_lvalue(object, out, depth)?;
                    let av = self.emit_expr(&args[0], out, depth)?;
                    let _ = writeln!(out, "{}{}_push(&({}), {});", ind, acty, olv, av);
                    return Ok("SWAN_UNIT".to_owned());
                }
                _ => {}
            }

            let type_def = match self.tc.types.get(obj_ty) {
                Type::Struct(d) | Type::Enum(d) => *d,
                _ => unreachable!("typechecked method receiver"),
            };
            let method_def = self.resolution.methods[&(type_def, *field)];
            let mut c_args = vec![self.emit_expr(object, out, depth)?];
            for a in args {
                c_args.push(self.emit_expr(a, out, depth)?);
            }
            return Ok(format!(
                "{}({})",
                self.fn_c_name(method_def),
                c_args.join(", ")
            ));
        }

        Err("error: indirect function call not yet supported in native C codegen\n".to_owned())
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
                    "{}{} {} = {{ .len = 0, .cap = 0, .data = NULL }}; const char* {} = {}; const char* {} = {}; size_t _sl = strlen({});",
                    ind, cty, tmp, stmp, c_args[0], septmp, c_args[1], septmp
                );
                let _ = writeln!(
                    out,
                    "{}if (_sl == 0) {{ {}_push(&{}, {}); }} else {{ const char* _c = {}; const char* _h; while ((_h = strstr(_c, {})) != NULL) {{ size_t _n = (size_t)(_h - _c); char* _p = (char*)malloc(_n + 1); memcpy(_p, _c, _n); _p[_n] = '\\0'; {}_push(&{}, _p); _c = _h + _sl; }} {}_push(&{}, _c); }}",
                    ind, cty, tmp, stmp, stmp, septmp, cty, tmp, cty, tmp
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
            ("io", "eprint") => Ok(format!("swan_std_io_eprint({})", c_args[0])),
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
        let lv = self.emit_expr(lhs, out, depth)?;
        if let ExprKind::Call { callee, args } = &rhs.kind {
            if let ExprKind::Var(_) = callee.kind {
                let def_id = self.resolution.node_to_def[&callee.id];
                let mut c_args = vec![lv];
                for a in args {
                    c_args.push(self.emit_expr(a, out, depth)?);
                }
                return Ok(format!("{}({})", self.fn_c_name(def_id), c_args.join(", ")));
            }
        } else if let ExprKind::Var(_) = rhs.kind {
            let def_id = self.resolution.node_to_def[&rhs.id];
            return Ok(format!("{}({})", self.fn_c_name(def_id), lv));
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
