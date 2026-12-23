use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process;

use swan::ast::Item;
use swan::codegen::compile_file_to_executable;
use swan::diagnostics::DiagnosticBag;
use swan::diagnostics::color::{self, ColorMode};
use swan::doctor;
use swan::driver::{check_file, run_file, run_test_file};
use swan::fmt::format_source;
use swan::lexer::lex;
use swan::lsp::run_stdio_lsp;
use swan::parser::parse;
use swan::project::{
    add_dependency, collect_test_files, create_new_project, find_project_root,
    init_existing_project, load_manifest, remove_dependency, write_lockfile,
};
use swan::source::{SourceMap, StringInterner};

fn print_usage() {
    let c = color::enabled_for_stdout();
    let title = format!(
        "Swan {} - The Swan package manager and build tool",
        env!("CARGO_PKG_VERSION")
    );
    println!("{}", color::bold_cyan(&title, c));
    println!();
    println!("{}", color::bold_green("USAGE:", c));
    println!("    swan <COMMAND> [OPTIONS]");
    println!();
    println!("{}", color::bold_green("COMMANDS:", c));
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
    println!("    add <pkg>        Add a dependency to swan.toml and update swan.lock");
    println!("    remove <pkg>     Remove a dependency from swan.toml and update swan.lock");
    println!("    lsp              Start the Swan Language Server over stdio");
    println!("    doctor           Diagnose installation, environment, compiler, project");
    println!();
    println!("{}", color::bold_green("OPTIONS:", c));
    println!("    -h, --help                Print help information");
    println!("    -V, --version             Print version information");
    println!("        --color <auto|always|never>");
}

fn eprint_err_msg(msg: &str) {
    let c = color::enabled_for_stderr();
    if let Some(rest) = msg.strip_prefix("error:") {
        eprint!("{}{}", color::bold_red("error:", c), rest);
    } else {
        eprint!("{}", msg);
    }
}

fn status_stdout(verb: &str, rest: &str) {
    let c = color::enabled_for_stdout();
    println!("{} {}", color::bold_green(verb, c), rest);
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
            println!("swan {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        _ => {}
    }

    let cmd = args[0].as_str();
    let rest = &args[1..];

    let mut manifest_path: Option<String> = None;
    let mut dep_path: Option<String> = None;
    let mut dep_git: Option<String> = None;
    let mut release = false;
    let mut check_only = false;
    let mut verbose = false;
    let mut json = false;
    let mut project: Option<String> = None;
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
            "--json" => json = true,
            "--project" => {
                project = Some(parse_flag_value(rest, &mut i, "--project"));
            }
            "--all-targets" | "--nocapture" | "--lib" | "--bin" | "-q" | "--quiet" => {}
            "--manifest-path" => {
                manifest_path = Some(parse_flag_value(rest, &mut i, "--manifest-path"));
            }
            "--path" => {
                dep_path = Some(parse_flag_value(rest, &mut i, "--path"));
            }
            "--git" => {
                dep_git = Some(parse_flag_value(rest, &mut i, "--git"));
            }
            "--color" => {
                let v = parse_flag_value(rest, &mut i, "--color");
                match v.as_str() {
                    "auto" => color::set_color_mode(ColorMode::Auto),
                    "always" => color::set_color_mode(ColorMode::Always),
                    "never" => color::set_color_mode(ColorMode::Never),
                    _ => {
                        eprint_err_msg(&format!(
                            "error: invalid color mode `{}` (expected auto, always, or never)\n",
                            v
                        ));
                        process::exit(2);
                    }
                }
            }
            "--" => break,
            flag if flag.starts_with('-') => {
                eprint_err_msg(&format!(
                    "error: unknown flag `{}` for `swan {}`\n",
                    flag, cmd
                ));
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
                eprint_err_msg("error: `swan new` requires a project name\n");
                process::exit(2);
            };
            let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            match create_new_project(name, &cwd) {
                Ok(root) => {
                    status_stdout(
                        "     Created",
                        &format!("Swan project `{}` at {}", name, root.display()),
                    );
                    println!("Next steps:");
                    println!("  cd {}", name);
                    println!("  swan run");
                    println!("  swan test");
                }
                Err(e) => {
                    eprint_err_msg(&e);
                    process::exit(1);
                }
            }
        }
        "init" => {
            let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            if let Err(e) = init_existing_project(&cwd, positional.first().map(String::as_str)) {
                eprint_err_msg(&e);
                process::exit(1);
            }
            status_stdout(
                " Initialized",
                &format!("Swan project in {}", cwd.display()),
            );
        }
        "check" => {
            let path = match resolve_entry_file(
                positional.first().map(String::as_str),
                manifest_path.as_deref(),
            ) {
                Ok(p) => p,
                Err(e) => {
                    eprint_err_msg(&e);
                    process::exit(1);
                }
            };
            if verbose {
                eprintln!(
                    "{} {}",
                    color::bold_cyan("    Checking", color::enabled_for_stderr()),
                    path.display()
                );
            }
            if let Err(e) = check_file(&path) {
                eprint_err_msg(&e);
                process::exit(1);
            }
            if verbose {
                status_stdout("    Finished", &format!("check `{}`", path.display()));
            }
        }
        "build" => {
            let root = match resolve_project_root(manifest_path.as_deref()) {
                Ok(r) => r,
                Err(e) => {
                    eprint_err_msg(&e);
                    process::exit(1);
                }
            };
            let manifest = match load_manifest(&root) {
                Ok(m) => m,
                Err(e) => {
                    eprint_err_msg(&e);
                    process::exit(1);
                }
            };
            if !manifest.dependencies.is_empty() {
                let _ = write_lockfile(&root, &manifest);
            }
            let entry = root.join(&manifest.entry);
            let profile = if release { "release" } else { "debug" };
            let out_dir = root.join("build").join(profile);
            let out_bin = if cfg!(windows) {
                out_dir.join(format!("{}.exe", manifest.name))
            } else {
                out_dir.join(&manifest.name)
            };
            status_stdout(
                "   Compiling",
                &format!(
                    "{} v{} ({})",
                    manifest.name,
                    manifest.version,
                    root.display()
                ),
            );
            if let Err(e) = compile_file_to_executable(&entry, &out_bin, release) {
                eprint_err_msg(&e);
                process::exit(1);
            }
            status_stdout(
                "    Finished",
                &format!("`{}` profile [native] -> {}", profile, out_bin.display()),
            );
        }
        "run" => {
            let path = match resolve_entry_file(
                positional.first().map(String::as_str),
                manifest_path.as_deref(),
            ) {
                Ok(p) => p,
                Err(e) => {
                    eprint_err_msg(&e);
                    process::exit(1);
                }
            };
            let mut stdout = io::stdout().lock();
            if let Err(e) = run_file(&path, &mut stdout) {
                eprint_err_msg(&e);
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
                        eprint_err_msg(&e);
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
                            eprint_err_msg(&e);
                            process::exit(1);
                        }
                    }
                }
            }
            if !unformatted.is_empty() {
                let c = color::enabled_for_stderr();
                for f in unformatted {
                    eprintln!("{} {}", color::bold_yellow("Diff in", c), f.display());
                }
                process::exit(1);
            }
        }
        "clean" => {
            let root = match resolve_project_root(manifest_path.as_deref()) {
                Ok(r) => r,
                Err(e) => {
                    eprint_err_msg(&e);
                    process::exit(1);
                }
            };
            let build_dir = root.join("build");
            if build_dir.exists()
                && let Err(e) = fs::remove_dir_all(&build_dir)
            {
                eprint_err_msg(&format!(
                    "error: failed to remove `{}`: {}\n",
                    build_dir.display(),
                    e
                ));
                process::exit(1);
            }
            status_stdout("     Removed", &build_dir.display().to_string());
        }
        "add" => {
            let Some(pkg) = positional.first() else {
                eprint_err_msg("error: `swan add` requires a package name\n");
                process::exit(2);
            };
            let root = match resolve_project_root(manifest_path.as_deref()) {
                Ok(r) => r,
                Err(e) => {
                    eprint_err_msg(&e);
                    process::exit(1);
                }
            };
            let source = if let Some(p) = dep_path {
                format!("{{ path = \"{}\" }}", p.replace('\\', "/"))
            } else if let Some(g) = dep_git {
                format!("{{ git = \"{}\" }}", g)
            } else {
                positional
                    .get(1)
                    .cloned()
                    .unwrap_or_else(|| "0.1.0".to_owned())
            };
            match add_dependency(&root, pkg, &source) {
                Ok(_) => {
                    status_stdout(
                        "      Adding",
                        &format!("{} ({}) to swan.toml", pkg, source),
                    );
                }
                Err(e) => {
                    eprint_err_msg(&e);
                    process::exit(1);
                }
            }
        }
        "remove" => {
            let Some(pkg) = positional.first() else {
                eprint_err_msg("error: `swan remove` requires a package name\n");
                process::exit(2);
            };
            let root = match resolve_project_root(manifest_path.as_deref()) {
                Ok(r) => r,
                Err(e) => {
                    eprint_err_msg(&e);
                    process::exit(1);
                }
            };
            match remove_dependency(&root, pkg) {
                Ok(_) => {
                    status_stdout("    Removing", &format!("{} from swan.toml", pkg));
                }
                Err(e) => {
                    eprint_err_msg(&e);
                    process::exit(1);
                }
            }
        }
        "doc" => {
            let root = match resolve_project_root(manifest_path.as_deref()) {
                Ok(r) => r,
                Err(e) => {
                    eprint_err_msg(&e);
                    process::exit(1);
                }
            };
            let manifest = match load_manifest(&root) {
                Ok(m) => m,
                Err(e) => {
                    eprint_err_msg(&e);
                    process::exit(1);
                }
            };
            if !manifest.dependencies.is_empty() {
                let _ = write_lockfile(&root, &manifest);
            }
            let doc_dir = root.join("build").join("doc");
            if let Err(e) = fs::create_dir_all(&doc_dir) {
                eprint_err_msg(&format!(
                    "error: failed to create `{}`: {}\n",
                    doc_dir.display(),
                    e
                ));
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
                eprint_err_msg(&format!(
                    "error: failed to write `{}`: {}\n",
                    out_doc.display(),
                    e
                ));
                process::exit(1);
            }
            status_stdout("   Generated", &out_doc.display().to_string());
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
            let co = color::enabled_for_stdout();
            let ce = color::enabled_for_stderr();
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
                                    println!(
                                        "  {}  {}::{}",
                                        color::bold_green("PASS", co),
                                        file.display(),
                                        name
                                    );
                                    passed += 1;
                                }
                                Err(err) => {
                                    eprintln!(
                                        "  {}  {}::{}\n{}",
                                        color::bold_red("FAIL", ce),
                                        file.display(),
                                        name,
                                        err
                                    );
                                    failed += 1;
                                }
                            }
                        }
                    }
                    Err(err) => {
                        eprintln!(
                            "  {} {}\n{}",
                            color::bold_red("DISCOVERY ERROR", ce),
                            file.display(),
                            err
                        );
                        discovery_errors += 1;
                    }
                }
            }
            let p_str = color::bold_green(&format!("{} passed", passed), co);
            let f_str = if failed > 0 {
                color::bold_red(&format!("{} failed", failed), co)
            } else {
                format!("{} failed", failed)
            };
            let d_str = if discovery_errors > 0 {
                color::bold_red(&format!("{} discovery error(s)", discovery_errors), co)
            } else {
                format!("{} discovery error(s)", discovery_errors)
            };
            println!("\nSwan test summary: {}, {}, {}", p_str, f_str, d_str);
            if discovery_errors > 0 || failed > 0 || passed == 0 {
                if passed == 0 && failed == 0 && discovery_errors == 0 {
                    eprint_err_msg("error: no tests discovered\n");
                }
                process::exit(1);
            }
        }
        "doctor" => {
            let code = doctor::run_doctor(verbose, json, project.as_deref());
            if code != 0 {
                process::exit(code);
            }
        }
        _ => {
            print_usage();
            process::exit(2);
        }
    }
}
