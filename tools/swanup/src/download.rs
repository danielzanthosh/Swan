use crate::toolchain::{self, toolchain_dir};
use std::fs;
use std::io::Write;

pub fn current_target() -> Result<String, String> {
    let target = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        (os, arch) => {
            return Err(format!(
                "unsupported host target {os}/{arch}; prebuilt Swan binaries are not available for this platform"
            ));
        }
    };
    Ok(target.to_string())
}

fn release_tag(version: &str) -> Result<String, String> {
    if version != "latest" {
        return Ok(if version.starts_with('v') {
            version.to_string()
        } else {
            format!("v{version}")
        });
    }

    let client = reqwest::blocking::Client::new();
    let response = client
        .get("https://api.github.com/repos/danielzanthosh/Swan/releases/latest")
        .header("User-Agent", "swanup")
        .send()
        .map_err(|e| format!("failed to contact GitHub: {e}"))?
        .error_for_status()
        .map_err(|e| format!("GitHub API error: {e}"))?;
    let release: serde_json::Value = response
        .json()
        .map_err(|e| format!("invalid GitHub release response: {e}"))?;
    release
        .get("tag_name")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "GitHub release did not include a valid tag_name".to_string())
}

fn archive_name(target: &str) -> String {
    if target.starts_with("x86_64-pc-windows-") {
        "swan-windows-x86_64.zip".to_string()
    } else {
        match target {
            "x86_64-unknown-linux-gnu" => "swan-linux-x86_64.tar.gz",
            "aarch64-apple-darwin" => "swan-macos-arm64.tar.gz",
            "x86_64-apple-darwin" => "swan-macos-x86_64.tar.gz",
            _ => return format!("swan-{target}.tar.gz"),
        }
        .to_string()
    }
}

pub fn download_toolchain(version: &str) -> Result<String, String> {
    let home = toolchain::swanup_home();
    let target = current_target()?;
    let tag = release_tag(version)?;
    let version_no_v = tag.strip_prefix('v').unwrap_or(&tag);
    let archive = archive_name(&target);
    let url = format!("https://github.com/danielzanthosh/Swan/releases/download/{tag}/{archive}");
    println!("==> Downloading Swan {version_no_v} for {target} ...");

    let client = reqwest::blocking::Client::new();
    let bytes = client
        .get(&url)
        .header("User-Agent", "swanup")
        .send()
        .map_err(|e| format!("failed to download {url}: {e}"))?
        .error_for_status()
        .map_err(|e| format!("download failed ({url}): {e}"))?
        .bytes()
        .map_err(|e| e.to_string())?;

    let td = toolchain_dir(&home, version_no_v);
    let bindir = td.join("bin");
    let extension_dir = td.join("extensions");
    fs::create_dir_all(&bindir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&extension_dir).map_err(|e| e.to_string())?;

    #[cfg(windows)]
    extract_zip(&bytes, &bindir, &extension_dir)?;
    #[cfg(not(windows))]
    extract_tar_gz(&bytes, &bindir, &extension_dir)?;

    for binary in binary_names() {
        if !bindir.join(binary).is_file() {
            return Err(format!(
                "release archive {archive} is missing required binary {binary}"
            ));
        }
    }

    Ok(version_no_v.to_string())
}

#[cfg(windows)]
fn extract_zip(
    bytes: &[u8],
    bindir: &std::path::Path,
    extension_dir: &std::path::Path,
) -> Result<(), String> {
    let cursor = std::io::Cursor::new(bytes);
    let mut archive =
        zip::ZipArchive::new(cursor).map_err(|e| format!("invalid Swan ZIP archive: {e}"))?;

    for binary in binary_names() {
        let entry_name = format!("swan/bin/{binary}");
        let mut entry = archive
            .by_name(&entry_name)
            .map_err(|e| format!("archive is missing {entry_name}: {e}"))?;
        let mut output = fs::File::create(bindir.join(binary)).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut output).map_err(|e| e.to_string())?;
        output.flush().map_err(|e| e.to_string())?;
    }
    if let Ok(mut entry) = archive.by_name("swan/swan-language.vsix") {
        let mut output = fs::File::create(extension_dir.join("swan-language.vsix"))
            .map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut output).map_err(|e| e.to_string())?;
        output.flush().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn extract_tar_gz(
    bytes: &[u8],
    bindir: &std::path::Path,
    extension_dir: &std::path::Path,
) -> Result<(), String> {
    let gz = flate2::read::GzDecoder::new(bytes);
    let mut archive = tar::Archive::new(gz);
    let mut found = [false; 2];

    for entry in archive
        .entries()
        .map_err(|e| format!("invalid Swan tar archive: {e}"))?
    {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path().map_err(|e| e.to_string())?.into_owned();
        match path.to_str() {
            Some("swan/bin/swan") | Some("swan/bin/swanc") => {
                let (index, binary) = if path.ends_with("swan") {
                    (0, "swan")
                } else {
                    (1, "swanc")
                };
                let output_path = bindir.join(binary);
                let mut output = fs::File::create(&output_path).map_err(|e| e.to_string())?;
                std::io::copy(&mut entry, &mut output).map_err(|e| e.to_string())?;
                output.flush().map_err(|e| e.to_string())?;
                found[index] = true;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mut permissions =
                        output.metadata().map_err(|e| e.to_string())?.permissions();
                    permissions.set_mode(0o755);
                    output
                        .set_permissions(permissions)
                        .map_err(|e| e.to_string())?;
                }
            }
            Some("swan/swan-language.vsix") => {
                let mut output = fs::File::create(extension_dir.join("swan-language.vsix"))
                    .map_err(|e| e.to_string())?;
                std::io::copy(&mut entry, &mut output).map_err(|e| e.to_string())?;
                output.flush().map_err(|e| e.to_string())?;
            }
            _ => {}
        }
    }

    if !found.iter().all(|present| *present) {
        return Err("release archive is missing swan/bin/swan or swan/bin/swanc".into());
    }
    Ok(())
}

#[cfg(windows)]
fn binary_names() -> [&'static str; 2] {
    ["swan.exe", "swanc.exe"]
}

#[cfg(not(windows))]
fn binary_names() -> [&'static str; 2] {
    ["swan", "swanc"]
}

#[cfg(test)]
mod tests {
    use super::archive_name;

    #[test]
    fn release_asset_names_match_release_workflow() {
        assert_eq!(
            archive_name("x86_64-unknown-linux-gnu"),
            "swan-linux-x86_64.tar.gz"
        );
        assert_eq!(
            archive_name("aarch64-apple-darwin"),
            "swan-macos-arm64.tar.gz"
        );
        assert_eq!(
            archive_name("x86_64-apple-darwin"),
            "swan-macos-x86_64.tar.gz"
        );
        assert_eq!(
            archive_name("x86_64-pc-windows-msvc"),
            "swan-windows-x86_64.zip"
        );
    }
}
