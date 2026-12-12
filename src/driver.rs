use std::io::Write;

use crate::diagnostics::{Diagnostic, DiagnosticBag};
use crate::interp::interpret_main;
use crate::lexer::lex;
use crate::parser::parse;
use crate::resolve::resolve_program;
use crate::source::{SourceMap, StringInterner};
use crate::typecheck::{Type, typecheck_program};

pub fn check_source(file_name: &str, source: &str) -> Result<(), String> {
    let mut sources = SourceMap::new();
    let fid = sources.add_file(file_name, source);
    let mut interner = StringInterner::new();
    let mut diags = DiagnosticBag::new();

    let tokens = lex(fid, source, &mut interner, &mut diags);
    let program = parse(&tokens, &mut interner, &mut diags);
    let resolution = resolve_program(&program, &mut interner, &mut diags);
    let _tc = typecheck_program(&program, &resolution, &interner, &mut diags);

    if diags.has_errors() {
        Err(diags.render_all(&sources))
    } else {
        Ok(())
    }
}

pub fn run_source(file_name: &str, source: &str, output: &mut dyn Write) -> Result<(), String> {
    let mut sources = SourceMap::new();
    let fid = sources.add_file(file_name, source);
    let mut interner = StringInterner::new();
    let mut diags = DiagnosticBag::new();

    let tokens = lex(fid, source, &mut interner, &mut diags);
    let program = parse(&tokens, &mut interner, &mut diags);
    let resolution = resolve_program(&program, &mut interner, &mut diags);
    let tc = typecheck_program(&program, &resolution, &interner, &mut diags);

    let main_sym = interner.intern("main");
    if let Some(&main_def) = resolution.functions_by_name.get(&main_sym) {
        if let Some(&main_ty_id) = tc.def_types.get(&main_def) {
            if let Type::Function { params, ret } = tc.types.get(main_ty_id) {
                if !params.is_empty() || *ret != tc.types.unit {
                    let span = resolution.def(main_def).span;
                    diags.push(Diagnostic::error(
                        "E0400",
                        "`main` function must have signature `main()` returning `Unit`",
                        span,
                    ));
                }
            }
        }
    } else if !diags.has_errors() {
        diags.push(Diagnostic::error(
            "E0401",
            "`main` function not found",
            crate::source::Span::new(fid, 0, 0),
        ));
    }

    if diags.has_errors() {
        return Err(diags.render_all(&sources));
    }

    interpret_main(&program, &resolution, &interner, main_sym, output).map_err(|err| {
        Diagnostic::error("R0001", err.message, err.span).render(&sources)
    })?;

    Ok(())
}
