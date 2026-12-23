use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::ast::Item;
use crate::diagnostics::DiagnosticBag;
use crate::driver::load_imports;
use crate::lexer::lex;
use crate::parser::parse_with_id_start;
use crate::project::{find_project_root, load_manifest};
use crate::source::{SourceMap, StringInterner};
use crate::stdlib::{all_modules, module_functions};

#[derive(Copy, Clone, PartialEq, Eq)]
pub enum CheckStatus {
    Pass,
    Warning,
    Failure,
}

impl CheckStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            CheckStatus::Pass => "pass",
            CheckStatus::Warning => "warning",
            CheckStatus::Failure => "failure",
        }
    }
}

#[derive(Clone)]
pub struct Check {
    pub category: &'static str,
    pub name: &'static str,
    pub status: CheckStatus,
    pub message: String,
    pub fix: Option<String>,
}

#[derive(Clone)]
pub struct DoctorResult {
    pub swan_version: String,
    pub checks: Vec<Check>,
}

impl DoctorResult {
    pub fn counts(&self) -> (usize, usize, usize) {
        let mut pass = 0;
        let mut warn = 0;
        let mut fail = 0;
        for c in &self.checks {
            match c.status {
                CheckStatus::Pass => pass += 1,
                CheckStatus::Warning => warn += 1,
                CheckStatus::Failure => fail += 1,
            }
        }
        (pass, warn, fail)
    }

    pub fn overall(&self) -> CheckStatus {
        let (_, _, fail) = self.counts();
        if fail > 0 {
            CheckStatus::Failure
        } else {
            let (_, warn, _) = self.counts();
            if warn > 0 {
                CheckStatus::Warning
            } else {
                CheckStatus::Pass
            }
        }
    }
}

pub fn run_doctor(verbose: bool, json: bool, project: Option<&str>) -> i32 {
    let result = collect_checks(verbose, project);
    if json {
        print_json(&result);
    } else {
        print_human(&result, verbose);
    }
    if result.overall() == CheckStatus::Failure {
        1
    } else {
        0
    }
}

fn collect_checks(verbose: bool, project: Option<&str>) -> DoctorResult {
    let mut checks: Vec<Check> = Vec::new();

    // --- Installation ---
    let swan_exe = find_executable("swan");
    let swanc_exe = find_executable("swanc");
    let swanup_exe = find_executable("swanup");

    push_check(
        &mut checks,
        "installation",
        "swan executable",
        if swan_exe.is_some() {
            CheckStatus::Pass
        } else {
            CheckStatus::Failure
        },
        swan_exe
            .as_ref()
            .map(|p| format!("found at {}", p.display()))
            .unwrap_or_else(|| "not found on PATH".to_owned()),
        if swan_exe.is_none() {
            Some("install Swan via swanup or add the Swan bin directory to PATH".to_owned())
        } else {
            None
        },
    );

    push_check(
        &mut checks,
        "installation",
        "swanc executable",
        if swanc_exe.is_some() {
            CheckStatus::Pass
        } else {
            CheckStatus::Warning
        },
        swanc_exe
            .as_ref()
            .map(|p| format!("found at {}", p.display()))
            .unwrap_or_else(|| "not found on PATH".to_owned()),
        if swanc_exe.is_none() {
            Some("install swanc to enable native compilation".to_owned())
        } else {
            None
        },
    );

    push_check(
        &mut checks,
        "installation",
        "swanup executable",
        if swanup_exe.is_some() {
            CheckStatus::Pass
        } else {
            CheckStatus::Warning
        },
        swanup_exe
            .as_ref()
            .map(|p| format!("found at {}", p.display()))
            .unwrap_or_else(|| "not found on PATH (optional)".to_owned()),
        if swanup_exe.is_none() {
            Some("install swanup for toolchain management".to_owned())
        } else {
            None
        },
    );

    // Version consistency
    let swan_ver = swan_exe
        .as_ref()
        .and_then(|p| run_version(p))
        .unwrap_or_default();
    let swanc_ver = swanc_exe
        .as_ref()
        .and_then(|p| run_version(p))
        .unwrap_or_default();
    if swan_exe.is_some() && swanc_exe.is_some() {
        if !swan_ver.is_empty() && !swanc_ver.is_empty() && swan_ver == swanc_ver {
            push_check(
                &mut checks,
                "installation",
                "version consistency",
                CheckStatus::Pass,
                format!("swan {} and swanc {} agree", swan_ver, swanc_ver),
                None,
            );
        } else {
            push_check(
                &mut checks,
                "installation",
                "version consistency",
                CheckStatus::Warning,
                format!(
                    "swan version `{}` vs swanc version `{}`",
                    swan_ver, swanc_ver
                ),
                Some("reinstall or update the toolchain so versions match".to_owned()),
            );
        }
    }

    // --- Environment ---
    push_check(
        &mut checks,
        "environment",
        "operating system",
        CheckStatus::Pass,
        format!("{} ({})", env::consts::OS, env::consts::FAMILY),
        None,
    );
    push_check(
        &mut checks,
        "environment",
        "architecture",
        CheckStatus::Pass,
        env::consts::ARCH.to_owned(),
        None,
    );

    // PATH contains swan bin dir
    let path_contains_swan = swan_exe.as_ref().is_some_and(|p| {
        let dir = p.parent().map(|d| d.to_path_buf());
        let path_var = env::var_os("PATH").unwrap_or_default();
        dir.is_some_and(|d| env::split_paths(&path_var).any(|entry| entry == d))
    });
    push_check(
        &mut checks,
        "environment",
        "PATH configuration",
        if swan_exe.is_none() {
            CheckStatus::Warning
        } else if path_contains_swan {
            CheckStatus::Pass
        } else {
            CheckStatus::Warning
        },
        if swan_exe.is_none() {
            "swan not found; cannot assess PATH".to_owned()
        } else if path_contains_swan {
            "swan binary directory is on PATH".to_owned()
        } else {
            "swan binary directory is not on PATH".to_owned()
        },
        if !path_contains_swan && swan_exe.is_some() {
            Some("add the Swan bin directory to your PATH".to_owned())
        } else {
            None
        },
    );

    // C compiler
    let cc_available = find_executable("cc").is_some()
        || find_executable("gcc").is_some()
        || find_executable("clang").is_some();
    push_check(
        &mut checks,
        "environment",
        "C compiler (for native builds)",
        if cc_available {
            CheckStatus::Pass
        } else {
            CheckStatus::Warning
        },
        if cc_available {
            "found".to_owned()
        } else {
            "not found".to_owned()
        },
        if !cc_available {
            Some(
                "install a C compiler (cc/gcc/clang) for `swan build` native compilation"
                    .to_owned(),
            )
        } else {
            None
        },
    );

    // --- Compiler ---
    push_check(
        &mut checks,
        "compiler",
        "compiler availability (swanc)",
        if swanc_exe.is_some() {
            CheckStatus::Pass
        } else {
            CheckStatus::Failure
        },
        if swanc_exe.is_some() {
            "available".to_owned()
        } else {
            "unavailable".to_owned()
        },
        if swanc_exe.is_none() {
            Some("install swanc to enable native compilation".to_owned())
        } else {
            None
        },
    );

    if let Some(swanc) = &swanc_exe {
        let ver = run_version(swanc).unwrap_or_default();
        push_check(
            &mut checks,
            "compiler",
            "compiler version",
            if ver.is_empty() {
                CheckStatus::Warning
            } else {
                CheckStatus::Pass
            },
            if ver.is_empty() {
                "could not determine version".to_owned()
            } else {
                ver
            },
            None,
        );
    }

    // Compiler health check
    let health = compiler_health_check(swanc_exe.as_ref());
    push_check(
        &mut checks,
        "compiler",
        "compiler health check",
        health.0,
        health.1,
        health.2,
    );

    // --- Project ---
    let project_dir = resolve_project_dir(project);
    let root = project_dir.as_ref().and_then(|d| find_project_root(d));
    let has_project = root.is_some();

    push_check(
        &mut checks,
        "project",
        "Swan project detected",
        if has_project {
            CheckStatus::Pass
        } else {
            CheckStatus::Warning
        },
        if has_project {
            format!("found at {}", root.as_ref().unwrap().display())
        } else {
            "no swan.toml found".to_owned()
        },
        if !has_project {
            Some("run `swan new <name>` or `swan init` to create a project".to_owned())
        } else {
            None
        },
    );

    if let Some(root) = &root {
        // entry file
        let manifest = load_manifest(root);
        match &manifest {
            Ok(m) => {
                let entry = root.join(&m.entry);
                push_check(
                    &mut checks,
                    "project",
                    "entry file exists",
                    if entry.is_file() {
                        CheckStatus::Pass
                    } else {
                        CheckStatus::Failure
                    },
                    if entry.is_file() {
                        format!("{}", entry.display())
                    } else {
                        format!("missing: {}", entry.display())
                    },
                    if !entry.is_file() {
                        Some("check `entry` in swan.toml".to_owned())
                    } else {
                        None
                    },
                );

                // src and tests dirs
                push_check(
                    &mut checks,
                    "project",
                    "project structure (src/, tests/)",
                    if root.join("src").is_dir() {
                        CheckStatus::Pass
                    } else {
                        CheckStatus::Warning
                    },
                    format!(
                        "src/ {} , tests/ {}",
                        if root.join("src").is_dir() {
                            "present"
                        } else {
                            "missing"
                        },
                        if root.join("tests").is_dir() {
                            "present"
                        } else {
                            "missing"
                        }
                    ),
                    if !root.join("src").is_dir() {
                        Some("create src/ directory with source files".to_owned())
                    } else {
                        None
                    },
                );

                // Validate imports in all .swan files
                let mut import_issues: Vec<String> = Vec::new();
                let mut swan_files: Vec<PathBuf> = Vec::new();
                collect_swan_files(root, &mut swan_files);
                for file in &swan_files {
                    validate_imports_in_file(file, root, &mut import_issues);
                }
                if import_issues.is_empty() {
                    push_check(
                        &mut checks,
                        "project",
                        "module import paths",
                        CheckStatus::Pass,
                        format!("validated {} source file(s)", swan_files.len()),
                        None,
                    );
                } else {
                    for issue in &import_issues {
                        push_check(
                            &mut checks,
                            "project",
                            "module import path",
                            CheckStatus::Failure,
                            issue.clone(),
                            Some(
                                "fix the import statement to use slash-separated paths".to_owned(),
                            ),
                        );
                    }
                }

                // Dependencies
                if m.dependencies.is_empty() {
                    push_check(
                        &mut checks,
                        "dependencies",
                        "declared dependencies",
                        CheckStatus::Pass,
                        "none declared".to_owned(),
                        None,
                    );
                } else {
                    for dep in &m.dependencies {
                        let (status, msg, fix) = validate_dependency(dep, root);
                        push_check(
                            &mut checks,
                            "dependencies",
                            "dependency",
                            status,
                            format!("{}: {}", dep.name, msg),
                            fix,
                        );
                    }
                }

                // lockfile
                if !m.dependencies.is_empty() {
                    push_check(
                        &mut checks,
                        "dependencies",
                        "lockfile (swan.lock)",
                        if root.join("swan.lock").is_file() {
                            CheckStatus::Pass
                        } else {
                            CheckStatus::Warning
                        },
                        if root.join("swan.lock").is_file() {
                            "present".to_owned()
                        } else {
                            "missing".to_owned()
                        },
                        if !root.join("swan.lock").is_file() {
                            Some("run `swan build` to regenerate swan.lock".to_owned())
                        } else {
                            None
                        },
                    );
                }
            }
            Err(e) => {
                push_check(
                    &mut checks,
                    "project",
                    "manifest (swan.toml)",
                    CheckStatus::Failure,
                    e.to_string(),
                    Some("fix swan.toml syntax".to_owned()),
                );
            }
        }
    } else if project_dir.is_some() {
        push_check(
            &mut checks,
            "project",
            "manifest (swan.toml)",
            CheckStatus::Warning,
            "no project root found (no swan.toml)".to_owned(),
            Some("run `swan init` in this directory".to_owned()),
        );
    }

    // verbose extra: list std modules
    if verbose {
        push_check(
            &mut checks,
            "environment",
            "standard library modules",
            CheckStatus::Pass,
            format!("{} modules available", all_modules().len()),
            None,
        );
    }

    DoctorResult {
        swan_version: env!("CARGO_PKG_VERSION").to_owned(),
        checks,
    }
}

fn push_check(
    checks: &mut Vec<Check>,
    category: &'static str,
    name: &'static str,
    status: CheckStatus,
    message: String,
    fix: Option<String>,
) {
    checks.push(Check {
        category,
        name,
        status,
        message,
        fix,
    });
}

fn find_executable(name: &str) -> Option<PathBuf> {
    // Check current exe's directory first
    if let Ok(cur) = env::current_exe()
        && let Some(dir) = cur.parent()
    {
        let candidate = if cfg!(windows) {
            dir.join(format!("{}.exe", name))
        } else {
            dir.join(name)
        };
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    // Search PATH
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = if cfg!(windows) {
            dir.join(format!("{}.exe", name))
        } else {
            dir.join(name)
        };
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn run_version(exe: &Path) -> Option<String> {
    let out = Command::new(exe).arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    // "swan 0.1.2" -> "0.1.2"
    s.split_whitespace().last().map(|x| x.to_owned())
}

fn resolve_project_dir(project: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = project {
        Some(PathBuf::from(p))
    } else {
        env::current_dir().ok()
    }
}

fn compiler_health_check(swanc: Option<&PathBuf>) -> (CheckStatus, String, Option<String>) {
    let Some(swanc) = swanc else {
        return (
            CheckStatus::Failure,
            "skipped (swanc unavailable)".to_owned(),
            Some("install swanc first".to_owned()),
        );
    };
    let dir = env::temp_dir().join("swan_doctor_health");
    let _ = fs::remove_dir_all(&dir);
    if fs::create_dir_all(&dir).is_err() {
        return (
            CheckStatus::Warning,
            "could not create temp directory".to_owned(),
            None,
        );
    }
    let src = dir.join("health.swan");
    let bin = dir.join("health");
    if fs::write(&src, "fn main() {\n}\n").is_err() {
        return (
            CheckStatus::Warning,
            "could not write health-check source".to_owned(),
            None,
        );
    }
    let compile = Command::new(swanc)
        .args(["--emit", "bin", "-o"])
        .arg(&bin)
        .arg(&src)
        .output();
    match compile {
        Ok(out) if out.status.success() => {
            let run = Command::new(&bin).output();
            let _ = fs::remove_dir_all(&dir);
            match run {
                Ok(r) if r.status.success() => (
                    CheckStatus::Pass,
                    "compiled and ran trivial program".to_owned(),
                    None,
                ),
                Ok(r) => (
                    CheckStatus::Failure,
                    format!("health program exited non-zero: {}", r.status),
                    Some("check compiler installation".to_owned()),
                ),
                Err(e) => (
                    CheckStatus::Failure,
                    format!("could not run health program: {}", e),
                    Some("check compiler installation".to_owned()),
                ),
            }
        }
        Ok(out) => {
            let _ = fs::remove_dir_all(&dir);
            let msg = String::from_utf8_lossy(&out.stderr);
            (
                CheckStatus::Failure,
                format!("health compile failed: {}", msg.trim()),
                Some("check compiler installation".to_owned()),
            )
        }
        Err(e) => {
            let _ = fs::remove_dir_all(&dir);
            (
                CheckStatus::Failure,
                format!("could not invoke swanc: {}", e),
                Some("check compiler installation".to_owned()),
            )
        }
    }
}

fn collect_swan_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name != "target" && name != "build" {
                collect_swan_files(&p, out);
            }
        } else if p.extension().and_then(|e| e.to_str()) == Some("swan") {
            out.push(p);
        }
    }
}

fn validate_imports_in_file(file: &Path, root: &Path, issues: &mut Vec<String>) {
    let src = match fs::read_to_string(file) {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut sm = SourceMap::new();
    let fid = sm.add_file(file.display().to_string(), &src);
    let mut interner = StringInterner::new();
    let mut diags = DiagnosticBag::new();
    let tokens = lex(fid, &src, &mut interner, &mut diags);
    let (mut program, mut next_id) = parse_with_id_start(&tokens, &mut interner, &mut diags, 0);
    if diags.has_errors() {
        issues.push(format!("{}: parse errors", file.display()));
        return;
    }
    let base_dir = file.parent().unwrap_or(root);
    let mut visiting = std::collections::HashSet::new();
    if let Ok(canon) = file.canonicalize() {
        visiting.insert(canon);
    }
    load_imports(
        &mut program,
        base_dir,
        &mut sm,
        &mut interner,
        &mut diags,
        &mut visiting,
        &mut next_id,
    );
    if diags.has_errors() {
        for d in diags.items() {
            issues.push(format!("{}: {}", file.display(), d.message));
        }
        return;
    }
    // Extra validation: every import path resolves
    for item in &program.items {
        if let Item::Import(imp) = item {
            if imp
                .path
                .first()
                .is_some_and(|s| interner.resolve(*s) == "std")
            {
                if imp.path.len() != 2 || module_functions(interner.resolve(imp.path[1])).is_none()
                {
                    issues.push(format!(
                        "{}: unknown standard library module `{}`",
                        file.display(),
                        imp.path
                            .iter()
                            .map(|s| interner.resolve(*s))
                            .collect::<Vec<_>>()
                            .join("/")
                    ));
                }
            } else {
                let mut rel = PathBuf::new();
                for seg in &imp.path {
                    rel.push(interner.resolve(*seg));
                }
                rel.set_extension("swan");
                let target = base_dir.join(&rel);
                if !target.is_file() {
                    issues.push(format!(
                        "{}: missing local module `{}`",
                        file.display(),
                        imp.path
                            .iter()
                            .map(|s| interner.resolve(*s))
                            .collect::<Vec<_>>()
                            .join("/")
                    ));
                }
            }
        }
    }
}

fn validate_dependency(
    dep: &crate::project::DependencySpec,
    root: &Path,
) -> (CheckStatus, String, Option<String>) {
    let src = dep.source.trim();
    if src.starts_with('{') && src.ends_with('}') {
        // parse path/git
        if src.contains("path =") {
            // extract path value roughly
            return (CheckStatus::Pass, format!("path dependency: {}", src), None);
        }
        if src.contains("git =") {
            return (CheckStatus::Pass, format!("git dependency: {}", src), None);
        }
        return (
            CheckStatus::Warning,
            format!("unrecognized dependency source: {}", src),
            Some("use a version string or { path = ... } / { git = ... }".to_owned()),
        );
    }
    // version string
    if src.is_empty() {
        return (
            CheckStatus::Failure,
            "empty dependency source".to_owned(),
            Some("specify a version or source".to_owned()),
        );
    }
    // check path deps relative to root exist
    if src.starts_with('.') || src.starts_with('/') {
        let p = root.join(src);
        if !p.exists() {
            return (
                CheckStatus::Warning,
                format!("path `{}` does not exist", src),
                Some("verify the dependency path".to_owned()),
            );
        }
    }
    (CheckStatus::Pass, format!("version `{}`", src), None)
}

fn print_human(result: &DoctorResult, verbose: bool) {
    let c = false; // no color for doctor output simplicity? keep plain
    let _ = c;
    let _ = verbose;
    println!("Swan Doctor");
    println!("Swan version: {}", result.swan_version);
    println!();
    let mut current_cat = "";
    for check in &result.checks {
        if check.category != current_cat {
            current_cat = check.category;
            println!("[{}]", current_cat);
        }
        let status = match check.status {
            CheckStatus::Pass => "PASS",
            CheckStatus::Warning => "WARN",
            CheckStatus::Failure => "FAIL",
        };
        println!("  {} {}: {}", status, check.name, check.message);
        if let Some(fix) = &check.fix {
            println!("       fix: {}", fix);
        }
    }
    println!();
    let (p, w, f) = result.counts();
    println!("Summary: {} passed, {} warnings, {} failures", p, w, f);
    println!("Overall: {}", result.overall().as_str());
}

fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn print_json(result: &DoctorResult) {
    let mut out = String::new();
    out.push('{');
    out.push_str(&format!(
        "\"swan_version\":{},",
        escape_json(&result.swan_version)
    ));
    out.push_str("\"checks\":[");
    for (i, c) in result.checks.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('{');
        out.push_str(&format!("\"category\":{},", escape_json(c.category)));
        out.push_str(&format!("\"name\":{},", escape_json(c.name)));
        out.push_str(&format!("\"status\":{},", escape_json(c.status.as_str())));
        out.push_str(&format!("\"message\":{},", escape_json(&c.message)));
        match &c.fix {
            Some(f) => out.push_str(&format!("\"fix\":{}", escape_json(f))),
            None => out.push_str("\"fix\":null"),
        }
        out.push('}');
    }
    out.push_str("],");
    let (p, w, f) = result.counts();
    out.push_str(&format!(
        "\"summary\":{{\"passed\":{},\"warnings\":{},\"failures\":{},\"overall\":{}}}",
        p,
        w,
        f,
        escape_json(result.overall().as_str())
    ));
    out.push('}');
    println!("{}", out);
    let _ = io::stdout().flush();
}
