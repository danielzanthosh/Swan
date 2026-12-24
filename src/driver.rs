use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::ast::{Item, Program};
use crate::diagnostics::{Diagnostic, DiagnosticBag};
use crate::interp::{RuntimeError, interpret_function, interpret_main};
use crate::lexer::lex;
use crate::mir::lower_program;
use crate::ownership::check_ownership;
use crate::parser::MAX_AST_DEPTH;
use crate::parser::{ast_max_depth, parse_with_id_start};
use crate::resolve::{ResolutionMap, resolve_program};
use crate::source::{FileId, SourceMap, Span, StringInterner, Symbol};
use crate::typecheck::{Type, TypeCheckResult, typecheck_program};

/// Stack size for the thread running the tree-walking interpreter.
/// Each Swan call consumes several KB of host stack (recursive eval),
/// so on a default 1-2 MiB main/test thread stack the host would
/// overflow — crashing the whole process — long before the call-depth
/// guard can fire. 256 MiB (lazily committed by the OS) keeps the
/// guard reachable: exceeding it is a graceful R0001 error.
const INTERP_STACK_SIZE: usize = 256 << 20;

/// Lets the scoped interpreter thread borrow the caller's writer.
/// Safe here because the scoped thread is joined before the caller
/// regains access, and the interpreter joins its own internal
/// threads before returning.
struct SendMutPtr<'a>(*mut (dyn Write + 'a));
unsafe impl Send for SendMutPtr<'_> {}
unsafe impl Sync for SendMutPtr<'_> {}

pub fn check_source(file_name: &str, source: &str) -> Result<(), String> {
    check_with_base(file_name, source, None)
}

pub fn check_file(path: &Path) -> Result<(), String> {
    let source = fs::read_to_string(path)
        .map_err(|e| format!("error: failed to read `{}`: {}\n", path.display(), e))?;
    let base_dir = path.parent().map(|p| p.to_path_buf());
    check_with_base(&path.display().to_string(), &source, base_dir.as_deref())
}

pub fn run_source(file_name: &str, source: &str, output: &mut dyn Write) -> Result<(), String> {
    run_with_base(file_name, source, None, output)
}

pub fn run_file(path: &Path, output: &mut dyn Write) -> Result<(), String> {
    let source = fs::read_to_string(path)
        .map_err(|e| format!("error: failed to read `{}`: {}\n", path.display(), e))?;
    let base_dir = path.parent().map(|p| p.to_path_buf());
    run_with_base(
        &path.display().to_string(),
        &source,
        base_dir.as_deref(),
        output,
    )
}

pub(crate) fn load_imports(
    program: &mut Program,
    base_dir: &Path,
    sources: &mut SourceMap,
    interner: &mut StringInterner,
    diags: &mut DiagnosticBag,
    visiting: &mut HashSet<PathBuf>,
    next_id: &mut u32,
) {
    for item in &mut program.items {
        if let Item::Import(imp) = item {
            if imp
                .path
                .first()
                .is_some_and(|s| interner.resolve(*s) == "std")
            {
                if imp.path.len() != 2
                    || crate::stdlib::module_functions(interner.resolve(imp.path[1])).is_none()
                {
                    let name: String = imp
                        .path
                        .iter()
                        .map(|s| interner.resolve(*s))
                        .collect::<Vec<_>>()
                        .join("/");
                    diags.push(Diagnostic::error(
                        "E0204",
                        format!("unknown standard library module `{}`", name),
                        imp.span,
                    ));
                }
                continue;
            }
            let mut rel = PathBuf::new();
            let mut rel_display = String::new();
            for (idx, seg) in imp.path.iter().enumerate() {
                rel.push(interner.resolve(*seg));
                if idx > 0 {
                    rel_display.push('/');
                }
                rel_display.push_str(interner.resolve(*seg));
            }
            rel.set_extension("swan");
            let target = base_dir.join(&rel);
            let canon = target.canonicalize().unwrap_or_else(|_| target.clone());
            if !visiting.insert(canon.clone()) {
                diags.push(Diagnostic::error(
                    "E0204",
                    format!("circular import detected for `{}`", rel_display),
                    imp.span,
                ));
                continue;
            }
            match fs::read_to_string(&target) {
                Ok(src) => {
                    let fid = sources.add_file(target.display().to_string(), &src);
                    let tokens = lex(fid, &src, interner, diags);
                    let (mut sub_prog, updated_id) =
                        parse_with_id_start(&tokens, interner, diags, *next_id);
                    *next_id = updated_id;
                    let sub_dir = target.parent().unwrap_or(base_dir);
                    load_imports(
                        &mut sub_prog,
                        sub_dir,
                        sources,
                        interner,
                        diags,
                        visiting,
                        next_id,
                    );
                    imp.items = sub_prog.items;
                }
                Err(e) => {
                    diags.push(Diagnostic::error(
                        "E0204",
                        format!("cannot load module `{}`: {}", rel_display, e),
                        imp.span,
                    ));
                }
            }
            visiting.remove(&canon);
        }
    }
}

fn check_with_base(file_name: &str, source: &str, base_dir: Option<&Path>) -> Result<(), String> {
    let mut sources = SourceMap::new();
    let fid = sources.add_file(file_name, source);
    let mut interner = StringInterner::new();
    let mut diags = DiagnosticBag::new();

    let tokens = lex(fid, source, &mut interner, &mut diags);
    let (mut program, mut next_id) = parse_with_id_start(&tokens, &mut interner, &mut diags, 0);
    if let Some(dir) = base_dir {
        let mut visiting = HashSet::new();
        if let Ok(canon) = Path::new(file_name).canonicalize() {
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
    let (max_depth, max_span) = ast_max_depth(&program);
    if max_depth > MAX_AST_DEPTH {
        diags.push(Diagnostic::error(
            "E0105",
            format!("maximum nesting depth exceeded (limit {MAX_AST_DEPTH})"),
            max_span.unwrap_or_else(|| Span::new(fid, 0, 0)),
        ));
        return Err(diags.render_all(&sources));
    }

    let resolution = resolve_program(&program, &mut interner, &mut diags);
    let tc = typecheck_program(&program, &resolution, &interner, &mut diags);
    if !diags.has_errors() {
        let mir = lower_program(&program, &resolution);
        check_ownership(&mir, &resolution, &tc, &interner, &mut diags);
    }
    let main_sym = interner.intern("main");
    check_main_signature(&resolution, &tc, main_sym, fid, &mut diags);

    if diags.has_errors() {
        Err(diags.render_all(&sources))
    } else {
        Ok(())
    }
}

/// Enforce the `main() -> Unit` entry-point contract (E0400/E0401).
/// Shared by `check` and `run` so both entry points agree on validity.
fn check_main_signature(
    resolution: &ResolutionMap,
    tc: &TypeCheckResult,
    main_sym: Symbol,
    fid: FileId,
    diags: &mut DiagnosticBag,
) {
    if let Some(&main_def) = resolution.functions_by_name.get(&main_sym) {
        if let Some(&main_ty_id) = tc.def_types.get(&main_def)
            && let Type::Function { params, ret } = tc.types.get(main_ty_id)
            && (!params.is_empty() || *ret != tc.types.unit)
        {
            let span = resolution.def(main_def).span;
            diags.push(Diagnostic::error(
                "E0400",
                "`main` function must have signature `main()` returning `Unit`",
                span,
            ));
        }
    } else if !diags.has_errors() {
        diags.push(Diagnostic::error(
            "E0401",
            "`main` function not found",
            Span::new(fid, 0, 0),
        ));
    }
}

fn run_with_base<'w>(
    file_name: &str,
    source: &str,
    base_dir: Option<&Path>,
    output: &'w mut dyn Write,
) -> Result<(), String> {
    let mut sources = SourceMap::new();
    let fid = sources.add_file(file_name, source);
    let mut interner = StringInterner::new();
    let mut diags = DiagnosticBag::new();

    let tokens = lex(fid, source, &mut interner, &mut diags);
    let (mut program, mut next_id) = parse_with_id_start(&tokens, &mut interner, &mut diags, 0);
    if let Some(dir) = base_dir {
        let mut visiting = HashSet::new();
        if let Ok(canon) = Path::new(file_name).canonicalize() {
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
    let (max_depth, max_span) = ast_max_depth(&program);
    if max_depth > MAX_AST_DEPTH {
        diags.push(Diagnostic::error(
            "E0105",
            format!("maximum nesting depth exceeded (limit {MAX_AST_DEPTH})"),
            max_span.unwrap_or_else(|| Span::new(fid, 0, 0)),
        ));
        return Err(diags.render_all(&sources));
    }

    let resolution = resolve_program(&program, &mut interner, &mut diags);
    let tc = typecheck_program(&program, &resolution, &interner, &mut diags);
    if !diags.has_errors() {
        let mir = lower_program(&program, &resolution);
        check_ownership(&mir, &resolution, &tc, &interner, &mut diags);
    }

    let main_sym = interner.intern("main");
    check_main_signature(&resolution, &tc, main_sym, fid, &mut diags);

    if diags.has_errors() {
        return Err(diags.render_all(&sources));
    }

    let output_ptr = SendMutPtr(output as *mut (dyn Write + 'w));
    let output_ref = &output_ptr;
    let interp_result = std::thread::scope(|scope| {
        let spawned = std::thread::Builder::new()
            .stack_size(INTERP_STACK_SIZE)
            .spawn_scoped(scope, || unsafe {
                let out: &mut dyn Write = &mut *output_ref.0;
                interpret_main(&program, &resolution, &interner, main_sym, out).map(|_| ())
            });
        match spawned {
            Ok(handle) => match handle.join() {
                Ok(result) => result,
                Err(_) => Err(RuntimeError {
                    message: "interpreter panicked".into(),
                    span: Span::new(fid, 0, 0),
                }),
            },
            Err(e) => Err(RuntimeError {
                message: format!("failed to start interpreter thread: {e}"),
                span: Span::new(fid, 0, 0),
            }),
        }
    });
    interp_result
        .map_err(|err| Diagnostic::error("R0001", err.message, err.span).render(&sources))?;

    Ok(())
}

pub type TestRunResults = Vec<(String, Result<(), String>)>;

/// Runs every `test_*()` function in `path`, returning `(test_name, Result<(), err_msg>)`.
/// Returns `Err` if the file cannot be read, fails static checks, or contains invalid `test_*` signatures.
pub fn run_test_file(path: &Path) -> Result<TestRunResults, String> {
    let owned = path.to_path_buf();
    std::thread::scope(|scope| {
        let spawned = std::thread::Builder::new()
            .stack_size(INTERP_STACK_SIZE)
            .spawn_scoped(scope, move || run_test_file_inner(&owned));
        match spawned {
            Ok(handle) => match handle.join() {
                Ok(result) => result,
                Err(_) => Err("test runner panicked\n".to_string()),
            },
            Err(e) => Err(format!("failed to start test runner thread: {e}\n")),
        }
    })
}

fn run_test_file_inner(path: &Path) -> Result<TestRunResults, String> {
    let source = fs::read_to_string(path)
        .map_err(|e| format!("error: failed to read `{}`: {}\n", path.display(), e))?;
    let file_name = path.display().to_string();
    let base_dir = path.parent();

    let mut sources = SourceMap::new();
    let fid = sources.add_file(&file_name, &source);
    let mut interner = StringInterner::new();
    let mut diags = DiagnosticBag::new();

    let tokens = lex(fid, &source, &mut interner, &mut diags);
    let (mut program, mut next_id) = parse_with_id_start(&tokens, &mut interner, &mut diags, 0);
    if let Some(dir) = base_dir {
        let mut visiting = HashSet::new();
        if let Ok(canon) = path.canonicalize() {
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
    let (max_depth, max_span) = ast_max_depth(&program);
    if max_depth > MAX_AST_DEPTH {
        diags.push(Diagnostic::error(
            "E0105",
            format!("maximum nesting depth exceeded (limit {MAX_AST_DEPTH})"),
            max_span.unwrap_or_else(|| Span::new(fid, 0, 0)),
        ));
        return Err(diags.render_all(&sources));
    }

    let resolution = resolve_program(&program, &mut interner, &mut diags);
    let tc = typecheck_program(&program, &resolution, &interner, &mut diags);
    if !diags.has_errors() {
        let mir = lower_program(&program, &resolution);
        check_ownership(&mir, &resolution, &tc, &interner, &mut diags);
    }

    for func in program.functions() {
        let name = interner.resolve(func.name);
        if name.starts_with("test_") {
            if !func.params.is_empty() {
                diags.push(Diagnostic::error(
                    "E0500",
                    format!("test function `{}` must take 0 parameters", name),
                    func.name_span,
                ));
            }
            if let Some(&fn_def) = resolution.node_to_def.get(&func.id)
                && let Some(&fn_ty_id) = tc.def_types.get(&fn_def)
                && let Type::Function { ret, .. } = tc.types.get(fn_ty_id)
                && *ret != tc.types.unit
            {
                diags.push(Diagnostic::error(
                    "E0500",
                    format!("test function `{}` must return `Unit`", name),
                    func.name_span,
                ));
            }
        }
    }

    if diags.has_errors() {
        return Err(diags.render_all(&sources));
    }

    let mut results = Vec::new();
    for func in program.functions() {
        let name = interner.resolve(func.name).to_owned();
        if name.starts_with("test_") {
            let mut sink = Vec::new();
            let res = interpret_function(&program, &resolution, &interner, func.name, &mut sink)
                .map(|_| ())
                .map_err(|err| Diagnostic::error("R0001", err.message, err.span).render(&sources));
            results.push((name, res));
        }
    }
    Ok(results)
}
