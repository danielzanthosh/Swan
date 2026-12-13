use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencySpec {
    pub name: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwanManifest {
    pub name: String,
    pub version: String,
    pub entry: String,
    pub dependencies: Vec<DependencySpec>,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum ManifestSection {
    Package,
    Dependencies,
}

impl SwanManifest {
    pub fn parse(content: &str) -> Result<Self, String> {
        let mut name: Option<String> = None;
        let mut version: Option<String> = None;
        let mut entry: Option<String> = None;
        let mut dependencies = Vec::new();
        let mut seen_keys = HashSet::new();
        let mut seen_deps = HashSet::new();
        let mut section = ManifestSection::Package;

        for (idx, raw) in content.lines().enumerate() {
            let line_num = idx + 1;
            let line = strip_toml_comment(raw).trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') {
                if !line.ends_with(']') {
                    return Err(format!(
                        "error: malformed table header in swan.toml at line {}\n",
                        line_num
                    ));
                }
                let table = line[1..line.len() - 1].trim();
                match table {
                    "package" => section = ManifestSection::Package,
                    "dependencies" => section = ManifestSection::Dependencies,
                    _ => {
                        return Err(format!(
                            "error: unsupported table `[{}]` in swan.toml at line {}\n",
                            table, line_num
                        ));
                    }
                }
                continue;
            }

            let Some((k, v)) = line.split_once('=') else {
                return Err(format!(
                    "error: expected `key = \"value\"` in swan.toml at line {}\n",
                    line_num
                ));
            };
            let key = k.trim();
            if key.is_empty()
                || !key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return Err(format!(
                    "error: invalid key `{}` in swan.toml at line {}\n",
                    key, line_num
                ));
            }

            match section {
                ManifestSection::Package => {
                    if !seen_keys.insert(key.to_owned()) {
                        return Err(format!(
                            "error: duplicate key `{}` in swan.toml at line {}\n",
                            key, line_num
                        ));
                    }
                    let val = parse_toml_string(v.trim(), line_num)?;
                    match key {
                        "name" => name = Some(val),
                        "version" => version = Some(val),
                        "entry" => entry = Some(val),
                        other => {
                            return Err(format!(
                                "error: unknown field `{}` in swan.toml at line {}\n",
                                other, line_num
                            ));
                        }
                    }
                }
                ManifestSection::Dependencies => {
                    if !seen_deps.insert(key.to_owned()) {
                        return Err(format!(
                            "error: duplicate dependency `{}` in swan.toml at line {}\n",
                            key, line_num
                        ));
                    }
                    let raw_v = v.trim();
                    let source = if raw_v.starts_with('{') && raw_v.ends_with('}') {
                        raw_v.to_owned()
                    } else {
                        parse_toml_string(raw_v, line_num)?
                    };
                    dependencies.push(DependencySpec {
                        name: key.to_owned(),
                        source,
                    });
                }
            }
        }

        let name =
            name.ok_or_else(|| "error: missing required field `name` in swan.toml\n".to_owned())?;
        if !is_valid_project_name(&name) {
            return Err(format!(
                "error: invalid `name` `{}` in swan.toml (use letters, digits, `_`, or `-`)\n",
                name
            ));
        }

        let version = version
            .ok_or_else(|| "error: missing required field `version` in swan.toml\n".to_owned())?;
        if !is_valid_semver(&version) {
            return Err(format!(
                "error: invalid `version` `{}` in swan.toml (expected MAJOR.MINOR.PATCH)\n",
                version
            ));
        }

        let entry = entry
            .ok_or_else(|| "error: missing required field `entry` in swan.toml\n".to_owned())?;
        validate_entry_path(&entry)?;

        Ok(Self {
            name,
            version,
            entry,
            dependencies,
        })
    }

    pub fn render(&self) -> String {
        let mut out = format!(
            "[package]\nname = \"{}\"\nversion = \"{}\"\nentry = \"{}\"\n",
            self.name, self.version, self.entry
        );
        if !self.dependencies.is_empty() {
            out.push_str("\n[dependencies]\n");
            for dep in &self.dependencies {
                if dep.source.starts_with('{') {
                    out.push_str(&format!("{} = {}\n", dep.name, dep.source));
                } else {
                    out.push_str(&format!("{} = \"{}\"\n", dep.name, dep.source));
                }
            }
        }
        out
    }
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_str && ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_str = !in_str;
        } else if !in_str && ch == '#' {
            return &line[..idx];
        }
    }
    line
}

fn parse_toml_string(raw: &str, line_num: usize) -> Result<String, String> {
    if !raw.starts_with('"') || !raw.ends_with('"') || raw.len() < 2 {
        return Err(format!(
            "error: expected double-quoted string value in swan.toml at line {}\n",
            line_num
        ));
    }
    let inner = &raw[1..raw.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            let esc = chars.next().ok_or_else(|| {
                format!(
                    "error: trailing backslash in string in swan.toml at line {}\n",
                    line_num
                )
            })?;
            match esc {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => {
                    return Err(format!(
                        "error: unknown escape `\\{}` in swan.toml at line {}\n",
                        other, line_num
                    ));
                }
            }
        } else if ch == '"' {
            return Err(format!(
                "error: unexpected unescaped quote in swan.toml at line {}\n",
                line_num
            ));
        } else {
            out.push(ch);
        }
    }
    Ok(out)
}

fn is_valid_project_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn is_valid_semver(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

fn validate_entry_path(entry: &str) -> Result<(), String> {
    if entry.is_empty() {
        return Err("error: `entry` path in swan.toml cannot be empty\n".to_owned());
    }
    let p = Path::new(entry);
    if p.is_absolute() {
        return Err(format!(
            "error: `entry` path `{}` in swan.toml must be relative\n",
            entry
        ));
    }
    for comp in p.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err(format!(
                "error: `entry` path `{}` in swan.toml cannot escape project root\n",
                entry
            ));
        }
    }
    if p.extension().and_then(|e| e.to_str()) != Some("swan") {
        return Err(format!(
            "error: `entry` path `{}` in swan.toml must have `.swan` extension\n",
            entry
        ));
    }
    Ok(())
}

pub fn find_project_root(start: &Path) -> Option<PathBuf> {
    let mut cur = Some(start);
    while let Some(dir) = cur {
        if dir.join("swan.toml").is_file() {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

pub fn load_manifest(root: &Path) -> Result<SwanManifest, String> {
    let path = root.join("swan.toml");
    let content = fs::read_to_string(&path)
        .map_err(|e| format!("error: failed to read `{}`: {}\n", path.display(), e))?;
    SwanManifest::parse(&content)
}

pub fn write_lockfile(root: &Path, manifest: &SwanManifest) -> Result<(), String> {
    let mut lock = format!(
        "# Auto-generated by swan\nversion = 1\n\n[[package]]\nname = \"{}\"\nversion = \"{}\"\n",
        manifest.name, manifest.version
    );
    for dep in &manifest.dependencies {
        lock.push_str(&format!(
            "\n[[package]]\nname = \"{}\"\nsource = \"{}\"\n",
            dep.name,
            dep.source.replace('"', "\\\"")
        ));
    }
    fs::write(root.join("swan.lock"), lock)
        .map_err(|e| format!("error: failed to write swan.lock: {}\n", e))
}

pub fn add_dependency(root: &Path, name: &str, source: &str) -> Result<SwanManifest, String> {
    if !is_valid_project_name(name) {
        return Err(format!(
            "error: invalid package name `{}` (use letters, digits, `_`, or `-`)\n",
            name
        ));
    }
    let mut manifest = load_manifest(root)?;
    if let Some(existing) = manifest.dependencies.iter_mut().find(|d| d.name == name) {
        existing.source = source.to_owned();
    } else {
        manifest.dependencies.push(DependencySpec {
            name: name.to_owned(),
            source: source.to_owned(),
        });
    }
    fs::write(root.join("swan.toml"), manifest.render())
        .map_err(|e| format!("error: failed to write swan.toml: {}\n", e))?;
    write_lockfile(root, &manifest)?;
    Ok(manifest)
}

pub fn remove_dependency(root: &Path, name: &str) -> Result<SwanManifest, String> {
    let mut manifest = load_manifest(root)?;
    let before = manifest.dependencies.len();
    manifest.dependencies.retain(|d| d.name != name);
    if manifest.dependencies.len() == before {
        return Err(format!(
            "error: dependency `{}` not found in swan.toml\n",
            name
        ));
    }
    fs::write(root.join("swan.toml"), manifest.render())
        .map_err(|e| format!("error: failed to write swan.toml: {}\n", e))?;
    write_lockfile(root, &manifest)?;
    Ok(manifest)
}

pub fn create_new_project(name: &str, parent_dir: &Path) -> Result<PathBuf, String> {
    if !is_valid_project_name(name) {
        return Err(format!(
            "error: invalid project name `{}` (use letters, digits, `_`, or `-`)\n",
            name
        ));
    }

    let root = parent_dir.join(name);
    if root.exists() {
        return Err(format!(
            "error: destination `{}` already exists\n",
            root.display()
        ));
    }

    fs::create_dir_all(root.join("src"))
        .map_err(|e| format!("error: failed to create project directory: {}\n", e))?;
    fs::create_dir_all(root.join("tests"))
        .map_err(|e| format!("error: failed to create tests directory: {}\n", e))?;

    let manifest = format!(
        "name = \"{}\"\nversion = \"0.1.0\"\nentry = \"src/main.swan\"\n",
        name
    );
    fs::write(root.join("swan.toml"), manifest)
        .map_err(|e| format!("error: failed to write swan.toml: {}\n", e))?;

    let main_swan = format!(
        "fn greet(who: String) -> String {{\n    \"Hello from \\(who)!\"\n}}\n\nfn main() {{\n    print(greet(\"{}\"))\n}}\n",
        name
    );
    fs::write(root.join("src").join("main.swan"), main_swan)
        .map_err(|e| format!("error: failed to write src/main.swan: {}\n", e))?;

    let test_swan = "fn test_arithmetic() {\n    assert(2 + 2 == 4)\n}\n";
    fs::write(root.join("tests").join("basic_test.swan"), test_swan)
        .map_err(|e| format!("error: failed to write tests/basic_test.swan: {}\n", e))?;

    fs::write(root.join(".gitignore"), "build/\n")
        .map_err(|e| format!("error: failed to write .gitignore: {}\n", e))?;

    Ok(root)
}

pub fn init_existing_project(dir: &Path, custom_name: Option<&str>) -> Result<(), String> {
    let manifest_path = dir.join("swan.toml");
    if manifest_path.exists() {
        return Err(format!(
            "error: `swan.toml` already exists in `{}`\n",
            dir.display()
        ));
    }
    let dir_name = dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("swan_app");
    let name = custom_name.unwrap_or(dir_name);
    if !is_valid_project_name(name) {
        return Err(format!(
            "error: invalid project name `{}` (use letters, digits, `_`, or `-`)\n",
            name
        ));
    }
    fs::create_dir_all(dir.join("src"))
        .map_err(|e| format!("error: failed to create src/: {}\n", e))?;
    let manifest = format!(
        "name = \"{}\"\nversion = \"0.1.0\"\nentry = \"src/main.swan\"\n",
        name
    );
    fs::write(manifest_path, manifest)
        .map_err(|e| format!("error: failed to write swan.toml: {}\n", e))?;
    let main_path = dir.join("src").join("main.swan");
    if !main_path.exists() {
        let main_swan = format!("fn main() {{\n    print(\"Hello from {}!\")\n}}\n", name);
        fs::write(main_path, main_swan)
            .map_err(|e| format!("error: failed to write src/main.swan: {}\n", e))?;
    }
    Ok(())
}

pub fn collect_test_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect_recursive(&root.join("tests"), &mut files);
    collect_recursive(&root.join("src"), &mut files);
    files.sort();
    files
}

fn collect_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_recursive(&path, out);
        } else if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with("_test.swan"))
        {
            out.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_swan_toml_with_package_table_and_comments() {
        let toml = "# comment\n[package]\nname = \"demo_app\"\nversion = \"0.2.1\"\nentry = \"src/main.swan\" # inline\n";
        let m = SwanManifest::parse(toml).expect("valid manifest");
        assert_eq!(m.name, "demo_app");
        assert_eq!(m.version, "0.2.1");
        assert_eq!(m.entry, "src/main.swan");
    }

    #[test]
    fn rejects_missing_required_fields() {
        let err = SwanManifest::parse("name = \"demo\"\n").expect_err("missing version/entry");
        assert!(err.contains("version"));
    }

    #[test]
    fn rejects_unknown_field_with_line_number() {
        let err = SwanManifest::parse(
            "name = \"demo\"\nversion = \"0.1.0\"\nentry = \"src/main.swan\"\nfoo = \"bar\"\n",
        )
        .expect_err("unknown field");
        assert!(err.contains("unknown field `foo`"));
        assert!(err.contains("line 4"));
    }

    #[test]
    fn rejects_invalid_semver_and_traversal_entry() {
        let err_ver =
            SwanManifest::parse("name = \"demo\"\nversion = \"1.0\"\nentry = \"src/main.swan\"\n")
                .expect_err("bad semver");
        assert!(err_ver.contains("version"));

        let err_path =
            SwanManifest::parse("name = \"demo\"\nversion = \"0.1.0\"\nentry = \"../evil.swan\"\n")
                .expect_err("traversal");
        assert!(err_path.contains("escape project root"));
    }
}
