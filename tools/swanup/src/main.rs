mod download;
mod shim;
mod toolchain;

use clap::Parser;
use std::path::PathBuf;
use std::process::exit;

#[derive(Parser)]
#[command(name = "swanup", version, about = "The Swan toolchain manager", long_about = None)]
enum Cli {
    #[command(about = "Install a Swan toolchain version (e.g. 0.1.1 or latest)")]
    Install {
        #[arg(value_name = "VERSION")]
        version: String,
        #[arg(long, help = "Skip automatic VS Code extension installation")]
        no_editors: bool,
    },
    #[command(
        about = "Uninstall a Swan toolchain version, or all toolchains when VERSION is omitted"
    )]
    Uninstall {
        #[arg(value_name = "VERSION")]
        version: Option<String>,
    },
    #[command(about = "List installed Swan toolchains")]
    List,
    #[command(about = "Show or set the default toolchain")]
    Default {
        #[arg(value_name = "VERSION")]
        version: Option<String>,
    },
    #[command(
        about = "Show or set a per-directory toolchain override (writes swan-toolchain.toml)"
    )]
    Override {
        #[arg(value_name = "VERSION")]
        version: Option<String>,
    },
    #[command(about = "Run `swan` using a specific toolchain")]
    Run {
        #[arg(value_name = "TOOLCHAIN")]
        toolchain: String,
        #[arg(value_name = "ARGS")]
        args: Vec<String>,
    },
    #[command(about = "Install the latest Swan toolchain and set it as default")]
    Update {
        #[arg(long, help = "Skip automatic VS Code extension installation")]
        no_editors: bool,
    },
}

fn main() {
    // When invoked through a shim copy (named `swan` or `swanc`), delegate to
    // the active toolchain's binary instead of parsing the CLI.
    let exe = std::env::args().next().unwrap_or_default();
    let name = exe
        .rsplit_once(std::path::MAIN_SEPARATOR)
        .map(|(_, n)| n)
        .unwrap_or(&exe);
    match name {
        "swan" | "swan.exe" => {
            let code = shim::run("swan").unwrap_or_else(|e| {
                eprintln!("error: {e}");
                1
            });
            exit(code);
        }
        "swanc" | "swanc.exe" => {
            let code = shim::run("swanc").unwrap_or_else(|e| {
                eprintln!("error: {e}");
                1
            });
            exit(code);
        }
        _ => {}
    }

    let home = toolchain::swanup_home();
    let cli = Cli::parse();
    if let Err(e) = dispatch(&home, cli) {
        eprintln!("error: {e}");
        exit(1);
    }
}

fn dispatch(home: &PathBuf, cli: Cli) -> Result<(), String> {
    match cli {
        Cli::Install {
            version,
            no_editors,
        } => {
            let resolved = download::download_toolchain(&version)?;
            install_shims(home)?;
            install_vscode_extension(home, &resolved, no_editors);
            set_default_if_unset(home, &resolved)?;
            println!("  [ok] Installed Swan toolchain `{resolved}`");
            if toolchain::read_default(home).as_deref() == Some(&resolved) {
                println!("      (set as default)");
            }
            print_path_hint(home);
            Ok(())
        }
        Cli::Uninstall { version } => {
            match version {
                Some(version) => {
                    let td = toolchain::toolchain_dir(home, &version);
                    if !td.is_dir() {
                        return Err(format!("toolchain `{version}` is not installed"));
                    }
                    std::fs::remove_dir_all(&td).map_err(|e| e.to_string())?;
                    if toolchain::read_default(home).as_deref() == Some(&version) {
                        remove_if_exists(&toolchain::default_file(home))?;
                        println!("  [ok] Removed `{version}` as the default toolchain");
                    }
                    println!("  [ok] Uninstalled Swan toolchain `{version}`");
                    if toolchain::list_installed(home).is_empty() {
                        remove_shims(home)?;
                        uninstall_vscode_extension();
                        println!("  [ok] Removed swan and swanc shims (no toolchains remain)");
                    }
                }
                None => {
                    let toolchains = toolchain::toolchains_dir(home);
                    if toolchains.exists() {
                        std::fs::remove_dir_all(&toolchains).map_err(|e| e.to_string())?;
                    }
                    remove_if_exists(&toolchain::default_file(home))?;
                    remove_shims(home)?;
                    uninstall_vscode_extension();
                    println!("  [ok] Removed all Swan toolchains");
                    println!("  [ok] Removed swan and swanc shims");
                    println!("  [ok] Removed the default toolchain setting");
                    println!(
                        "      swanup itself remains installed; use the system uninstall script to remove it."
                    );
                }
            }
            Ok(())
        }
        Cli::List => {
            let installed = toolchain::list_installed(home);
            let default = toolchain::read_default(home);
            if installed.is_empty() {
                println!("No Swan toolchains installed.");
                return Ok(());
            }
            println!("Installed Swan toolchains:");
            for v in installed {
                let marker = if default.as_deref() == Some(&v) {
                    " (default)"
                } else {
                    ""
                };
                println!("  {v}{marker}");
            }
            Ok(())
        }
        Cli::Default { version } => match version {
            Some(v) => {
                if !toolchain::is_installed(home, &v) {
                    return Err(format!(
                        "toolchain `{v}` is not installed; run `swanup install {v}`"
                    ));
                }
                toolchain::set_default(home, &v)?;
                println!("  [ok] Default Swan toolchain set to `{v}`");
                Ok(())
            }
            None => match toolchain::read_default(home) {
                Some(v) => {
                    println!("{v}");
                    Ok(())
                }
                None => Err("no default Swan toolchain set".into()),
            },
        },
        Cli::Override { version } => match version {
            Some(v) => {
                toolchain::write_override(v)?;
                println!("  [ok] Toolchain override written to `swan-toolchain.toml`");
                Ok(())
            }
            None => match toolchain::read_override() {
                Some(v) => {
                    println!("{v}");
                    Ok(())
                }
                None => Err("no toolchain override in this directory".into()),
            },
        },
        Cli::Run {
            toolchain: tc,
            args,
        } => {
            if !toolchain::is_installed(home, &tc) {
                return Err(format!(
                    "toolchain `{tc}` is not installed; run `swanup install {tc}`"
                ));
            }
            let binary = home
                .join("toolchains")
                .join(&tc)
                .join("bin")
                .join(toolchain::binary_file_name("swan"));
            if !binary.is_file() {
                return Err(format!("toolchain `{tc}` is missing `swan` binary"));
            }
            let status = std::process::Command::new(binary)
                .args(args)
                .status()
                .map_err(|e| e.to_string())?;
            match status.code() {
                Some(code) => exit(code),
                None => exit(1),
            }
        }
        Cli::Update { no_editors } => {
            let resolved = download::download_toolchain("latest")?;
            install_shims(home)?;
            install_vscode_extension(home, &resolved, no_editors);
            toolchain::set_default(home, &resolved)?;
            println!("  [ok] Updated to Swan toolchain `{resolved}` (default)");
            print_path_hint(home);
            Ok(())
        }
    }
}

fn install_shims(home: &PathBuf) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bindir = toolchain::bin_dir(home);
    std::fs::create_dir_all(&bindir).map_err(|e| e.to_string())?;
    for b in ["swan", "swanc"] {
        let mut dst = bindir.join(b);
        if cfg!(windows) {
            dst.set_extension("exe");
        }
        std::fs::copy(&exe, &dst).map_err(|e| format!("failed to install shim `{b}`: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&dst)
                .map_err(|e| e.to_string())?
                .permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&dst, perms).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn remove_if_exists(path: &std::path::Path) -> Result<(), String> {
    if path.exists() {
        std::fs::remove_file(path)
            .map_err(|e| format!("failed to remove {}: {e}", path.display()))?;
    }
    Ok(())
}

fn remove_shims(home: &PathBuf) -> Result<(), String> {
    let bindir = toolchain::bin_dir(home);
    for name in ["swan", "swanc"] {
        let path = bindir.join(toolchain::binary_file_name(name));
        remove_if_exists(&path)?;
    }
    Ok(())
}

fn uninstall_vscode_extension() {
    if std::process::Command::new("code")
        .args(["--uninstall-extension", "swan-lang.swan-language"])
        .status()
        .is_ok_and(|status| status.success())
    {
        println!("  [ok] Uninstalled the VS Code extension");
    }
}

fn print_path_hint(home: &PathBuf) {
    let bindir = toolchain::bin_dir(home);
    println!();
    println!(
        "Add {} to your PATH to use `swan` and `swanc`: ",
        bindir.display()
    );
    #[cfg(unix)]
    println!("  export PATH=\"{}:$PATH\"", bindir.display());
    #[cfg(windows)]
    println!("  set PATH={};%PATH%", bindir.display());
}

fn set_default_if_unset(home: &PathBuf, version: &str) -> Result<(), String> {
    if toolchain::read_default(home).is_none() {
        toolchain::set_default(home, version)?;
    }
    Ok(())
}

fn install_vscode_extension(home: &std::path::Path, version: &str, no_editors: bool) {
    if no_editors {
        return;
    }
    let vsix = toolchain::toolchain_dir(home, version)
        .join("extensions")
        .join("swan-language.vsix");
    if !vsix.is_file() {
        eprintln!("warning: this release does not include the VS Code extension package");
        return;
    }
    if std::process::Command::new("code")
        .arg("--install-extension")
        .arg(&vsix)
        .arg("--force")
        .status()
        .is_ok_and(|status| status.success())
    {
        println!("  [ok] Installed/updated the VS Code extension");
    }
}
