use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process;

use swan::driver::{check_file, run_file, run_test_file};
use swan::fmt::format_source;
use swan::lsp::run_stdio_lsp;
use swan::project::{
    collect_test_files, create_new_project, find_project_root, load_manifest,
};

fn print_usage() {
    eprintln!("Swan 0.1.0");
    eprintln!("Usage:");
    eprintln!("  swan new <name>          Create a new Swan project (swan.toml + src/main.swan)");
    eprintln!("  swan run [file.swan]     Run a Swan file or the current project's entry point");
    eprintln!("  swan check [file.swan]   Check a Swan file or the current project");
    eprintln!("  swan test [file.swan]    Run Swan tests in a file or the current project");
    eprintln!("  swan fmt [file.swan]     Format a Swan file or all .swan files in the project");
    eprintln!("  swan lsp                 Start the Swan Language Server over stdio");
}

fn resolve_entry_file(arg: Option<&str>) -> Result<PathBuf, String> {
    if let Some(p) = arg {
        return Ok(PathBuf::from(p));
    }
    let cwd = env::current_dir()
        .map_err(|e| format!("error: cannot determine current directory: {}\n", e))?;
    let root = find_project_root(&cwd).ok_or_else(|| {
        "error: no `swan.toml` found in current or parent directories; pass a `.swan` file or run `swan new <name>`\n".to_owned()
    })?;
    let manifest = load_manifest(&root)?;
    Ok(root.join(manifest.entry))
}

fn format_path(path: &Path) -> Result<(), String> {
    let src = fs::read_to_string(path)
        .map_err(|e| format!("error: failed to read `{}`: {}\n", path.display(), e))?;
    let formatted = format_source(&src)?;
    fs::write(path, formatted)
        .map_err(|e| format!("error: failed to write `{}`: {}\n", path.display(), e))
}

fn collect_all_swan_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if p.file_name().and_then(|n| n.to_str()) != Some("target") {
                collect_all_swan_files(&p, out);
            }
        } else if p.extension().and_then(|e| e.to_str()) == Some("swan") {
            out.push(p);
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        print_usage();
        process::exit(2);
    }

    let cmd = args[1].as_str();
    let arg2 = args.get(2).map(String::as_str);

    match cmd {
        "lsp" => {
            if let Err(e) = run_stdio_lsp() {
                eprintln!("lsp error: {}", e);
                process::exit(1);
            }
        }
        "new" => {
            let Some(name) = arg2 else {
                eprintln!("error: `swan new` requires a project name");
                process::exit(2);
            };
            let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            match create_new_project(name, &cwd) {
                Ok(root) => {
                    println!("Created Swan project `{}` at {}", name, root.display());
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
        "check" => {
            let path = match resolve_entry_file(arg2) {
                Ok(p) => p,
                Err(e) => {
                    eprint!("{}", e);
                    process::exit(1);
                }
            };
            if let Err(e) = check_file(&path) {
                eprint!("{}", e);
                process::exit(1);
            }
        }
        "run" => {
            let path = match resolve_entry_file(arg2) {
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
            if let Some(p) = arg2 {
                if let Err(e) = format_path(Path::new(p)) {
                    eprint!("{}", e);
                    process::exit(1);
                }
            } else {
                let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
                let root = find_project_root(&cwd).unwrap_or(cwd);
                let mut files = Vec::new();
                collect_all_swan_files(&root, &mut files);
                for f in files {
                    if let Err(e) = format_path(&f) {
                        eprint!("{}", e);
                        process::exit(1);
                    }
                }
            }
        }
        "test" => {
            let files = if let Some(p) = arg2 {
                vec![PathBuf::from(p)]
            } else {
                let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
                let root = find_project_root(&cwd).unwrap_or(cwd);
                collect_test_files(&root)
            };

            let mut passed = 0usize;
            let mut failed = 0usize;
            let mut discovery_errors = 0usize;
            for file in files {
                match run_test_file(&file) {
                    Ok(results) => {
                        for (name, res) in results {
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
