use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process;

use swan::diagnostics::DiagnosticBag;
use swan::driver::{check_file, run_file};
use swan::lexer::lex;
use swan::mir::lower_program;
use swan::ownership::check_ownership;
use swan::parser::parse;
use swan::resolve::resolve_program;
use swan::source::{SourceMap, StringInterner};
use swan::typecheck::typecheck_program;

fn print_help() {
    println!("swanc 0.1.0 - The Swan compiler (interpreter-backed)");
    println!();
    println!("USAGE:");
    println!("    swanc [OPTIONS] <INPUT>");
    println!();
    println!("OPTIONS:");
    println!("    -h, --help                  Print help information");
    println!("    -V, --version               Print version information");
    println!("    -v, --verbose               Use verbose output");
    println!("    -o <FILENAME>               Write executable launcher script to <FILENAME>");
    println!("        --out-dir <DIR>         Write output to <DIR>");
    println!(
        "        --emit <TYPE>           Comma-separated: check, ast, mir, run (default: check)"
    );
    println!("    -O                          Equivalent to --opt-level 2");
    println!("        --opt-level <0|1|2|3>   Optimization level (accepted; interpreter mode)");
    println!("        --color <auto|always|never>");
    println!("        --error-format <human|json>");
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
                println!("swanc 0.1.0");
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
                    eprintln!("error: `--opt-level` requires a value (0, 1, 2, or 3)");
                    process::exit(2);
                };
                match v.as_str() {
                    "0" | "1" | "2" | "3" => _opt_level = v.parse().unwrap_or(0),
                    other => {
                        eprintln!("error: invalid optimization level `{}`", other);
                        process::exit(2);
                    }
                }
            }
            "-o" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("error: `-o` requires an output path");
                    process::exit(2);
                };
                out_file = Some(PathBuf::from(v));
            }
            "--out-dir" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("error: `--out-dir` requires a directory path");
                    process::exit(2);
                };
                out_dir = Some(PathBuf::from(v));
            }
            "--emit" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("error: `--emit` requires a value (check, ast, mir, run)");
                    process::exit(2);
                };
                for part in v.split(',') {
                    emit_list.push(part.trim().to_owned());
                }
            }
            "--color" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("error: `--color` requires auto, always, or never");
                    process::exit(2);
                };
                _color = v.clone();
            }
            "--error-format" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    eprintln!("error: `--error-format` requires human or json");
                    process::exit(2);
                };
                error_format = v.clone();
            }
            flag if flag.starts_with('-') => {
                eprintln!("error: unknown option `{}`", flag);
                process::exit(2);
            }
            path => {
                if input.is_some() {
                    eprintln!("error: multiple input files are not supported");
                    process::exit(2);
                }
                input = Some(PathBuf::from(path));
            }
        }
        i += 1;
    }

    let Some(input_path) = input else {
        eprintln!("error: no input filename given");
        process::exit(2);
    };

    if emit_list.is_empty() {
        emit_list.push("check".to_owned());
    }

    if verbose {
        eprintln!("swanc: compiling `{}`", input_path.display());
    }

    if error_format == "json" {
        if let Err(msg) = check_file(&input_path) {
            println!("{{\"status\":\"error\",\"message\":{:?}}}", msg);
            process::exit(1);
        }
    } else if let Err(msg) = check_file(&input_path) {
        eprint!("{}", msg);
        process::exit(1);
    }

    for kind in &emit_list {
        match kind.as_str() {
            "check" => {}
            "ast" => print_ast(&input_path),
            "mir" => print_mir(&input_path),
            "run" => {
                let mut stdout = io::stdout().lock();
                if let Err(e) = run_file(&input_path, &mut stdout) {
                    eprint!("{}", e);
                    process::exit(1);
                }
            }
            other => {
                eprintln!("error: unknown emit type `{}`", other);
                process::exit(2);
            }
        }
    }

    if out_file.is_some() || out_dir.is_some() {
        let stem = input_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("swan_out");
        let target_path = if let Some(f) = out_file {
            f
        } else {
            let dir = out_dir.unwrap();
            let _ = fs::create_dir_all(&dir);
            if cfg!(windows) {
                dir.join(format!("{}.cmd", stem))
            } else {
                dir.join(stem)
            }
        };
        let abs = input_path
            .canonicalize()
            .unwrap_or_else(|_| input_path.clone());
        let script = if cfg!(windows) {
            format!("@echo off\r\nswan run \"{}\" %*\r\n", abs.display())
        } else {
            format!(
                "#!/usr/bin/env sh\nexec swan run \"{}\" \"$@\"\n",
                abs.display()
            )
        };
        if let Err(e) = fs::write(&target_path, script) {
            eprintln!("error: failed to write `{}`: {}", target_path.display(), e);
            process::exit(1);
        }
        if verbose {
            eprintln!("swanc: wrote launcher `{}`", target_path.display());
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
