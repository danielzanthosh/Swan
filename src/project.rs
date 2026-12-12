use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwanManifest {
    pub name: String,
    pub version: String,
    pub entry: String,
}

impl SwanManifest {
    pub fn parse(content: &str) -> Self {
        let mut name = String::from("swan_app");
        let mut version = String::from("0.1.0");
        let mut entry = String::from("src/main.swan");

        for raw in content.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let key = k.trim();
                let val = v.trim().trim_matches('"').trim_matches('\'');
                match key {
                    "name" => name = val.to_owned(),
                    "version" => version = val.to_owned(),
                    "entry" => entry = val.to_owned(),
                    _ => {}
                }
            }
        }
        Self {
            name,
            version,
            entry,
        }
    }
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
    Ok(SwanManifest::parse(&content))
}

pub fn create_new_project(name: &str, parent_dir: &Path) -> Result<PathBuf, String> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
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
        "greet(who: String) -> String {{\n    \"Hello from \\(who)!\"\n}}\n\nmain() {{\n    print(greet(\"{}\"))\n}}\n",
        name
    );
    fs::write(root.join("src").join("main.swan"), main_swan)
        .map_err(|e| format!("error: failed to write src/main.swan: {}\n", e))?;

    let test_swan = "test_arithmetic() {\n    assert(2 + 2 == 4)\n}\n";
    fs::write(root.join("tests").join("basic_test.swan"), test_swan)
        .map_err(|e| format!("error: failed to write tests/basic_test.swan: {}\n", e))?;

    fs::write(root.join(".gitignore"), "build/\n")
        .map_err(|e| format!("error: failed to write .gitignore: {}\n", e))?;

    Ok(root)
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
    fn parses_swan_toml() {
        let m = SwanManifest::parse("name = \"demo\"\nversion = \"0.2.0\"\nentry = \"app.swan\"\n");
        assert_eq!(m.name, "demo");
        assert_eq!(m.version, "0.2.0");
        assert_eq!(m.entry, "app.swan");
    }
}
