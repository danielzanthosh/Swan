use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub fn swanup_home() -> PathBuf {
    env::var("SWANUP_HOME")
        .ok()
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".swanup")
        })
}

pub fn bin_dir(home: &Path) -> PathBuf {
    home.join("bin")
}

pub fn toolchains_dir(home: &Path) -> PathBuf {
    home.join("toolchains")
}

pub fn toolchain_dir(home: &Path, version: &str) -> PathBuf {
    toolchains_dir(home).join(version)
}

pub fn default_file(home: &Path) -> PathBuf {
    home.join("default")
}

pub fn set_default(home: &Path, version: &str) -> Result<(), String> {
    fs::create_dir_all(home).map_err(|e| e.to_string())?;
    fs::write(default_file(home), format!("{version}\n")).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn read_default(home: &Path) -> Option<String> {
    fs::read_to_string(default_file(home))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn binary_file_name(binary: &str) -> String {
    if cfg!(windows) {
        format!("{binary}.exe")
    } else {
        binary.to_string()
    }
}

pub fn is_installed(home: &Path, version: &str) -> bool {
    toolchain_dir(home, version)
        .join("bin")
        .join(binary_file_name("swan"))
        .is_file()
}

#[cfg(test)]
mod tests {
    use super::binary_file_name;

    #[test]
    fn binary_file_name_matches_host_platform() {
        if cfg!(windows) {
            assert_eq!(binary_file_name("swan"), "swan.exe");
            assert_eq!(binary_file_name("swanc"), "swanc.exe");
        } else {
            assert_eq!(binary_file_name("swan"), "swan");
            assert_eq!(binary_file_name("swanc"), "swanc");
        }
    }
}

pub fn list_installed(home: &Path) -> Vec<String> {
    let td = toolchains_dir(home);
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(&td) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    out.push(name.to_string());
                }
            }
        }
    }
    out.sort();
    out
}

pub fn write_override(version: String) -> Result<(), String> {
    let cwd = env::current_dir().map_err(|e| e.to_string())?;
    let content = format!("[toolchain]\nchannel = \"{version}\"\n");
    fs::write(cwd.join("swan-toolchain.toml"), content).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn read_override() -> Option<String> {
    let cwd = env::current_dir().ok()?;
    resolve_override(&cwd)
}

pub fn resolve_active(home: &Path) -> Result<String, String> {
    // 1. SWANUP_TOOLCHAIN environment variable
    if let Ok(v) = env::var("SWANUP_TOOLCHAIN") {
        if !v.is_empty() {
            return Ok(v);
        }
    }
    // 2. swan-toolchain.toml in the current directory or any parent
    let cwd = env::current_dir().map_err(|e| e.to_string())?;
    if let Some(ver) = resolve_override(&cwd) {
        return Ok(ver);
    }
    // 3. default file
    if let Some(ver) = read_default(home) {
        return Ok(ver);
    }
    Err(
        "no Swan toolchain selected. Run `swanup install <version>`, then `swanup default <version>`"
            .to_string(),
    )
}

fn resolve_override(cwd: &Path) -> Option<String> {
    let mut dir = cwd.to_path_buf();
    loop {
        let f = dir.join("swan-toolchain.toml");
        if f.is_file() {
            if let Some(ver) = parse_channel(&f) {
                return Some(ver);
            }
        }
        if !dir.pop() {
            break;
        }
    }
    None
}

fn parse_channel(path: &Path) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    let mut in_toolchain = false;
    for line in content.lines() {
        let t = line.trim();
        if t == "[toolchain]" {
            in_toolchain = true;
            continue;
        }
        if t.starts_with('[') && t.ends_with(']') {
            in_toolchain = false;
            continue;
        }
        if in_toolchain && t.starts_with("channel") {
            if let Some(rest) = t
                .strip_prefix("channel")
                .and_then(|r| r.trim().strip_prefix('='))
            {
                let val = rest.trim().trim_matches('"').trim_matches('\'');
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}
