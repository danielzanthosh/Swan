use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process;

use swan::ast::Item;
use swan::diagnostics::DiagnosticBag;
use swan::driver::{check_file, run_file, run_test_file};
use swan::fmt::format_source;
use swan::lexer::lex;
use swan::lsp::run_stdio_lsp;
use swan::parser::parse;
use swan::project::{
    collect_test_files, create_new_project, find_project_root, init_existing_project, load_manifest,
};
use swan::source::{SourceMap, StringInterner};

fn print_usage() {
    println!("Swan 0.1.0 - The Swan package manager and build tool");
    println!();
    println!("USAGE:");
    println!("    swan <COMMAND> [OPTIONS]");
    println!();
    println!("COMMANDS:");
    println!("    new <name>       Create a new Swan project");
    println!("    init             Initialize a Swan project in the current directory");
    println!(
        "    build            Compile/validate the project and emit runnable output in build/"
    );
    println!("    check            Analyze the project without executing");
    println!("    run [file]       Run a Swan file or the current project");
    println!("    test [filter]    Run Swan tests");
    println!("    fmt [--check]    Format Swan source files");
    println!("    doc              Generate Markdown API documentation in build/doc/");
    println!("    clean            Remove the build/ directory");
    println!("    lsp              Start the Swan Language Server over stdio");
    println!();
    println!("OPTIONS:");
    println!("    -h, --help       Print help information");
    println!("    -V, --version    Print version information");
}

fn resolve_project_root(manifest_path: Option<&str>) -> Result<PathBuf, String> {
    if let Some(mp) = manifest_path {
        let p = PathBuf::from(mp);
        let root = if p.is_file() {
            p.parent().unwrap_or_else(|| Path::new(".")).to_path_buf()
        } else {
            p
        };
        if !root.join("swan.toml").is_file() {
            return Err(format!(
                "error: could not find `swan.toml` at `{}`\n",
                root.display()
            ));
        }
        return Ok(root);
    }
    let cwd = env::current_dir()
        .map_err(|e| format!("error: cannot determine current directory: {}\n", e))?;
    find_project_root(&cwd).ok_or_else(|| {
        "error: no `swan.toml` found in current or parent directories; pass a `.swan` file or run `swan new <name>`\n".to_owned()
    })
}

fn resolve_entry_file(arg: Option<&str>, manifest_path: Option<&str>) -> Result<PathBuf, String> {
    if let Some(p) = arg {
        return Ok(PathBuf::from(p));
    }
    let root = resolve_project_root(manifest_path)?;
    let manifest = load_manifest(&root)?;
    Ok(root.join(manifest.entry))
}

fn format_path(path: &Path, check_only: bool) -> Result<bool, String> {
    let src = fs::read_to_string(path)
        .map_err(|e| format!("error: failed to read `{}`: {}\n", path.display(), e))?;
    let formatted = format_source(&src)?;
    if check_only {
        return Ok(src == formatted);
    }
    fs::write(path, formatted)
        .map_err(|e| format!("error: failed to write `{}`: {}\n", path.display(), e))?;
    Ok(true)
}

fn collect_all_swan_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name != "target" && name != "build" {
                collect_all_swan_files(&p, out);
            }
        } else if p.extension().and_then(|e| e.to_str()) == Some("swan") {
            out.push(p);
        }
    }
}

fn parse_flag_value(args: &[String], idx: &mut usize, flag: &str) -> String {
    *idx += 1;
    match args.get(*idx) {
        Some(v) => v.clone(),
        None => {
            eprintln!("error: `{}` requires a value", flag);
            process::exit(2);
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        print_usage();
        process::exit(2);
    }

    match args[0].as_str() {
        "-h" | "--help" => {
            print_usage();
            return;
        }
        "-V" | "--version" => {
            println!("swan 0.1.0");
            return;
        }
        _ => {}
    }

    let cmd = args[0].as_str();
    let rest = &args[1..];

    let mut manifest_path: Option<String> = None;
    let mut release = false;
    let mut check_only = false;
    let mut verbose = false;
    let mut positional: Vec<String> = Vec::new();

    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "-h" | "--help" => {
                print_usage();
                return;
            }
            "--release" => release = true,
            "--check" => check_only = true,
            "-v" | "--verbose" => verbose = true,
            "--all-targets" | "--nocapture" | "--lib" | "--bin" | "-q" | "--quiet" => {}
            "--manifest-path" => {
                manifest_path = Some(parse_flag_value(rest, &mut i, "--manifest-path"));
            }
            "--" => break,
            flag if flag.starts_with('-') => {
                eprintln!("error: unknown flag `{}` for `swan {}`", flag, cmd);
                process::exit(2);
            }
            val => positional.push(val.to_owned()),
        }
        i += 1;
    }

    match cmd {
        "lsp" => {
            if let Err(e) = run_stdio_lsp() {
                eprintln!("lsp error: {}", e);
                process::exit(1);
            }
        }
        "new" => {
            let Some(name) = positional.first() else {
                eprintln!("error: `swan new` requires a project name");
                process::exit(2);
            };
            let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            match create_new_project(name, &cwd) {
                Ok(root) => {
                    println!("     Created Swan project `{}` at {}", name, root.display());
                    println!("Next steps:");
                    println!("  cd {}", name);
                    println!("  swan run");
                    println!("  swan test");
                }
                Err(e) => {
                    eprint!("{}", e);
                    process::exit(1);
                }
            }
        }
        "init" => {
            let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            if let Err(e) = init_existing_project(&cwd, positional.first().map(String::as_str)) {
                eprint!("{}", e);
                process::exit(1);
            }
            println!("     Initialized Swan project in {}", cwd.display());
        }
        "check" => {
            let path = match resolve_entry_file(
                positional.first().map(String::as_str),
                manifest_path.as_deref(),
            ) {
                Ok(p) => p,
                Err(e) => {
                    eprint!("{}", e);
                    process::exit(1);
                }
            };
            if verbose {
                eprintln!("    Checking {}", path.display());
            }
            if let Err(e) = check_file(&path) {
                eprint!("{}", e);
                process::exit(1);
            }
        }
        "build" => {
            let root = match resolve_project_root(manifest_path.as_deref()) {
                Ok(r) => r,
                Err(e) => {
                    eprint!("{}", e);
                    process::exit(1);
                }
            };
            let manifest = match load_manifest(&root) {
                Ok(m) => m,
                Err(e) => {
                    eprint!("{}", e);
                    process::exit(1);
                }
            };
            let entry = root.join(&manifest.entry);
            if let Err(e) = check_file(&entry) {
                eprint!("{}", e);
                process::exit(1);
            }
            let profile = if release { "release" } else { "debug" };
            let out_dir = root.join("build").join(profile);
            if let Err(e) = fs::create_dir_all(&out_dir) {
                eprintln!("error: failed to create `{}`: {}", out_dir.display(), e);
                process::exit(1);
            }
            let abs_entry = entry.canonicalize().unwrap_or(entry);
            let out_bin = if cfg!(windows) {
                out_dir.join(format!("{}.cmd", manifest.name))
            } else {
                out_dir.join(&manifest.name)
            };
            let script = if cfg!(windows) {
                format!("@echo off\r\nswan run \"{}\" %*\r\n", abs_entry.display())
            } else {
                format!(
                    "#!/usr/bin/env sh\nexec swan run \"{}\" \"$@\"\n",
                    abs_entry.display()
                )
            };
            if let Err(e) = fs::write(&out_bin, script) {
                eprintln!("error: failed to write `{}`: {}", out_bin.display(), e);
                process::exit(1);
            }
            println!(
                "    Finished `{}` profile [interpreter-backed] -> {}",
                profile,
                out_bin.display()
            );
        }
        "run" => {
            let path = match resolve_entry_file(
                positional.first().map(String::as_str),
                manifest_path.as_deref(),
            ) {
                Ok(p) => p,
                Err(e) => {
                    eprint!("{}", e);
                    process::exit(1);
                }
            };
            let mut stdout = io::stdout().lock();
            if let Err(e) = run_file(&path, &mut stdout) {
                eprint!("{}", e);
                process::exit(1);
            }
        }
        "fmt" => {
            let mut unformatted = Vec::new();
            if let Some(p) = positional.first() {
                match format_path(Path::new(p), check_only) {
                    Ok(true) => {}
                    Ok(false) => unformatted.push(PathBuf::from(p)),
                    Err(e) => {
                        eprint!("{}", e);
                        process::exit(1);
                    }
                }
            } else {
                let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
                let root = find_project_root(&cwd).unwrap_or(cwd);
                let mut files = Vec::new();
                collect_all_swan_files(&root, &mut files);
                for f in files {
                    match format_path(&f, check_only) {
                        Ok(true) => {}
                        Ok(false) => unformatted.push(f),
                        Err(e) => {
                            eprint!("{}", e);
                            process::exit(1);
                        }
                    }
                }
            }
            if !unformatted.is_empty() {
                for f in unformatted {
                    eprintln!("Diff in {}", f.display());
                }
                process::exit(1);
            }
        }
        "clean" => {
            let root = match resolve_project_root(manifest_path.as_deref()) {
                Ok(r) => r,
                Err(e) => {
                    eprint!("{}", e);
                    process::exit(1);
                }
            };
            let build_dir = root.join("build");
            if build_dir.exists()
                && let Err(e) = fs::remove_dir_all(&build_dir)
            {
                eprintln!("error: failed to remove `{}`: {}", build_dir.display(), e);
                process::exit(1);
            }
            println!("     Removed {}", build_dir.display());
        }
        "doc" => {
            let root = match resolve_project_root(manifest_path.as_deref()) {
                Ok(r) => r,
                Err(e) => {
                    eprint!("{}", e);
                    process::exit(1);
                }
            };
            let manifest = match load_manifest(&root) {
                Ok(m) => m,
                Err(e) => {
                    eprint!("{}", e);
                    process::exit(1);
                }
            };
            let doc_dir = root.join("build").join("doc");
            if let Err(e) = fs::create_dir_all(&doc_dir) {
                eprintln!("error: failed to create `{}`: {}", doc_dir.display(), e);
                process::exit(1);
            }
            let mut files = Vec::new();
            collect_all_swan_files(&root.join("src"), &mut files);
            let mut md = format!("# {} (`{}`)\n\n", manifest.name, manifest.version);
            for file in files {
                if let Ok(src) = fs::read_to_string(&file) {
                    let mut sm = SourceMap::new();
                    let fid = sm.add_file(file.display().to_string(), &src);
                    let mut interner = StringInterner::new();
                    let mut diags = DiagnosticBag::new();
                    let tokens = lex(fid, &src, &mut interner, &mut diags);
                    let prog = parse(&tokens, &mut interner, &mut diags);
                    md.push_str(&format!("## `{}`\n\n", file.display()));
                    for item in &prog.items {
                        match item {
                            Item::Function(f) => {
                                md.push_str(&format!("- `fn {}`\n", interner.resolve(f.name)));
                            }
                            Item::Struct(s) => {
                                md.push_str(&format!("- `struct {}`\n", interner.resolve(s.name)));
                            }
                            Item::Enum(e) => {
                                md.push_str(&format!("- `enum {}`\n", interner.resolve(e.name)));
                            }
                            _ => {}
                        }
                    }
                    md.push('\n');
                }
            }
            let out_doc = doc_dir.join("index.md");
            if let Err(e) = fs::write(&out_doc, md) {
                eprintln!("error: failed to write `{}`: {}", out_doc.display(), e);
                process::exit(1);
            }
            println!("   Generated {}", out_doc.display());
        }
        "test" => {
            let arg = positional.first().map(String::as_str);
            let (files, filter) = if let Some(p) = arg {
                if Path::new(p).is_file() {
                    (vec![PathBuf::from(p)], None)
                } else {
                    let root =
                        resolve_project_root(manifest_path.as_deref()).unwrap_or_else(|_| {
                            env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
                        });
                    (collect_test_files(&root), Some(p.to_owned()))
                }
            } else {
                let root = resolve_project_root(manifest_path.as_deref())
                    .unwrap_or_else(|_| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
                (collect_test_files(&root), None)
            };

            let mut passed = 0usize;
            let mut failed = 0usize;
            let mut discovery_errors = 0usize;
            for file in files {
                match run_test_file(&file) {
                    Ok(results) => {
                        for (name, res) in results {
                            if let Some(ref f) = filter
                                && !name.contains(f)
                            {
                                continue;
                            }
                            match res {
                                Ok(()) => {
                                    println!("  PASS  {}::{}", file.display(), name);
                                    passed += 1;
                                }
                                Err(err) => {
                                    eprintln!("  FAIL  {}::{}\n{}", file.display(), name, err);
                                    failed += 1;
                                }
                            }
                        }
                    }
                    Err(err) => {
                        eprintln!("  DISCOVERY ERROR {}\n{}", file.display(), err);
                        discovery_errors += 1;
                    }
                }
            }
            println!(
                "\nSwan test summary: {} passed, {} failed, {} discovery error(s)",
                passed, failed, discovery_errors
            );
            if discovery_errors > 0 || failed > 0 || passed == 0 {
                if passed == 0 && failed == 0 && discovery_errors == 0 {
                    eprintln!("error: no tests discovered");
                }
                process::exit(1);
            }
        }
        _ => {
            print_usage();
            process::exit(2);
        }
    }
}
