use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process;

use swan::codegen::compile_file_to_executable;
use swan::diagnostics::DiagnosticBag;
use swan::diagnostics::color::{self, ColorMode};
use swan::driver::{check_file, run_file};
use swan::lexer::lex;
use swan::llvm::compile_file_to_llvm_ir;
use swan::mir::lower_program;
use swan::ownership::check_ownership;
use swan::parser::parse;
use swan::resolve::resolve_program;
use swan::source::{SourceMap, StringInterner};
use swan::typecheck::typecheck_program;

fn print_help() {
    let c = color::enabled_for_stdout();
    let title = format!(
        "swanc {} - The Swan native compiler",
        env!("CARGO_PKG_VERSION")
    );
    println!("{}", color::bold_cyan(&title, c));
    println!();
    println!("{}", color::bold_green("USAGE:", c));
    println!("    swanc [OPTIONS] <INPUT>");
    println!();
    println!("{}", color::bold_green("OPTIONS:", c));
    println!("    -h, --help                  Print help information");
    println!("    -V, --version               Print version information");
    println!("    -v, --verbose               Use verbose output");
    println!("    -o <FILENAME>               Write native binary to <FILENAME>");
    println!("        --out-dir <DIR>         Write output to <DIR>");
    println!(
        "        --emit <TYPE>           Comma-separated: bin, llvm-ir, check, ast, mir, run (default: bin)"
    );
    println!("    -O                          Equivalent to --opt-level 2");
    println!("        --opt-level <0|1|2|3>   Optimization level (0-1 debug, 2-3 release)");
    println!("        --color <auto|always|never>");
    println!("        --error-format <human|json>");
}

fn eprint_err_msg(msg: &str) {
    let c = color::enabled_for_stderr();
    if let Some(rest) = msg.strip_prefix("error:") {
        eprint!("{}{}", color::bold_red("error:", c), rest);
    } else {
        eprint!("{}", msg);
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        print_help();
        process::exit(2);
    }

    let mut input: Option<PathBuf> = None;
    let mut out_file: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut emit_list: Vec<String> = Vec::new();
    let mut error_format = String::from("human");
    let mut verbose = false;
    let mut _opt_level = 0u8;
    let mut _color = String::from("auto");

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                print_help();
                return;
            }
            "-V" | "--version" => {
                println!("swanc {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "-v" | "--verbose" => {
                verbose = true;
            }
            "-O" => {
                _opt_level = 2;
            }
            "--opt-level" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprint_err_msg("error: `--opt-level` requires a value (0, 1, 2, or 3)\n");
                    process::exit(2);
                };
                match v.as_str() {
                    "0" | "1" | "2" | "3" => _opt_level = v.parse().unwrap_or(0),
                    other => {
                        eprint_err_msg(&format!("error: invalid optimization level `{}`\n", other));
                        process::exit(2);
                    }
                }
            }
            "-o" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprint_err_msg("error: `-o` requires an output path\n");
                    process::exit(2);
                };
                out_file = Some(PathBuf::from(v));
            }
            "--out-dir" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprint_err_msg("error: `--out-dir` requires a directory path\n");
                    process::exit(2);
                };
                out_dir = Some(PathBuf::from(v));
            }
            "--emit" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprint_err_msg(
                        "error: `--emit` requires a value (bin, check, ast, mir, run)\n",
                    );
                    process::exit(2);
                };
                for part in v.split(',') {
                    emit_list.push(part.trim().to_owned());
                }
            }
            "--color" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprint_err_msg("error: `--color` requires auto, always, or never\n");
                    process::exit(2);
                };
                match v.as_str() {
                    "auto" => color::set_color_mode(ColorMode::Auto),
                    "always" => color::set_color_mode(ColorMode::Always),
                    "never" => color::set_color_mode(ColorMode::Never),
                    other => {
                        eprint_err_msg(&format!(
                            "error: invalid color mode `{}` (expected auto, always, or never)\n",
                            other
                        ));
                        process::exit(2);
                    }
                }
                _color = v.clone();
            }
            "--error-format" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprint_err_msg("error: `--error-format` requires human or json\n");
                    process::exit(2);
                };
                error_format = v.clone();
            }
            flag if flag.starts_with('-') => {
                eprint_err_msg(&format!("error: unknown option `{}`\n", flag));
                process::exit(2);
            }
            path => {
                if input.is_some() {
                    eprint_err_msg("error: multiple input files are not supported\n");
                    process::exit(2);
                }
                input = Some(PathBuf::from(path));
            }
        }
        i += 1;
    }

    let Some(input_path) = input else {
        eprint_err_msg("error: no input filename given\n");
        process::exit(2);
    };

    if emit_list.is_empty() {
        emit_list.push("bin".to_owned());
    }

    if verbose {
        eprintln!(
            "{} compiling `{}`",
            color::bold_cyan("swanc:", color::enabled_for_stderr()),
            input_path.display()
        );
    }

    if error_format == "json" {
        color::set_color_mode(ColorMode::Never);
        if let Err(msg) = check_file(&input_path) {
            println!("{{\"status\":\"error\",\"message\":{:?}}}", msg);
            process::exit(1);
        }
    } else if let Err(msg) = check_file(&input_path) {
        eprint_err_msg(&msg);
        process::exit(1);
    }

    for kind in &emit_list {
        match kind.as_str() {
            "check" => {
                let c = color::enabled_for_stdout();
                let name = input_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("input");
                println!("Checking {}...", name);
                println!("{}", color::bold_green("✓ No errors found.", c));
            }
            "ast" => print_ast(&input_path),
            "mir" => print_mir(&input_path),
            "llvm-ir" => match compile_file_to_llvm_ir(&input_path) {
                Ok(ir) => {
                    if let Some(ref f) = out_file {
                        if let Err(e) = std::fs::write(f, ir) {
                            eprint_err_msg(&format!("could not write output: {}", e));
                            process::exit(1);
                        }
                    } else {
                        print!("{}", ir);
                    }
                }
                Err(e) => {
                    eprint_err_msg(&e);
                    process::exit(1);
                }
            },
            "run" => {
                let mut stdout = io::stdout().lock();
                if let Err(e) = run_file(&input_path, &mut stdout) {
                    eprint_err_msg(&e);
                    process::exit(1);
                }
            }
            "bin" => {
                let stem = input_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("swan_out");
                let target_path = if let Some(ref f) = out_file {
                    f.clone()
                } else {
                    let dir = out_dir.clone().unwrap_or_else(|| PathBuf::from("."));
                    if cfg!(windows) {
                        dir.join(format!("{}.exe", stem))
                    } else {
                        dir.join(stem)
                    }
                };
                if let Err(e) =
                    compile_file_to_executable(&input_path, &target_path, _opt_level >= 2)
                {
                    eprint_err_msg(&e);
                    process::exit(1);
                }
                if verbose {
                    eprintln!(
                        "{} wrote native binary `{}`",
                        color::bold_green("swanc:", color::enabled_for_stderr()),
                        target_path.display()
                    );
                }
            }
            other => {
                eprint_err_msg(&format!("error: unknown emit type `{}`\n", other));
                process::exit(2);
            }
        }
    }
}

fn print_ast(path: &Path) {
    let Ok(src) = fs::read_to_string(path) else {
        return;
    };
    let mut sm = SourceMap::new();
    let fid = sm.add_file(path.display().to_string(), &src);
    let mut interner = StringInterner::new();
    let mut diags = DiagnosticBag::new();
    let tokens = lex(fid, &src, &mut interner, &mut diags);
    let prog = parse(&tokens, &mut interner, &mut diags);
    println!("Program ({} top-level items)", prog.items.len());
    for item in &prog.items {
        println!("  {:?}", item);
    }
}

fn print_mir(path: &Path) {
    let Ok(src) = fs::read_to_string(path) else {
        return;
    };
    let mut sm = SourceMap::new();
    let fid = sm.add_file(path.display().to_string(), &src);
    let mut interner = StringInterner::new();
    let mut diags = DiagnosticBag::new();
    let tokens = lex(fid, &src, &mut interner, &mut diags);
    let prog = parse(&tokens, &mut interner, &mut diags);
    let res = resolve_program(&prog, &mut interner, &mut diags);
    let tc = typecheck_program(&prog, &res, &interner, &mut diags);
    let bodies = lower_program(&prog, &res);
    check_ownership(&bodies, &res, &tc, &interner, &mut diags);
    for body in bodies {
        println!(
            "fn {:?} ({} basic blocks):",
            interner.resolve(res.def(body.fn_def).name),
            body.blocks.len()
        );
        for (idx, bb) in body.blocks.iter().enumerate() {
            println!("  bb{}: {:?} -> {:?}", idx, bb.stmts, bb.terminator);
        }
    }
}
