use crate::toolchain::{self, toolchain_dir};
use std::fs;

pub fn current_target() -> Result<String, String> {
    let target = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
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
    if version == "latest" {
        let client = reqwest::blocking::Client::new();
        let text = client
            .get("https://api.github.com/repos/danielzanthosh/Swan/releases/latest")
            .header("User-Agent", "swanup")
            .send()
            .map_err(|e| format!("failed to contact GitHub: {e}"))?
            .error_for_status()
            .map_err(|e| format!("GitHub API error: {e}"))?
            .text()
            .map_err(|e| e.to_string())?;
        extract_tag(&text)
            .map(|s| s.to_string())
            .ok_or_else(|| "GitHub release did not include a tag_name".to_string())
    } else if version.starts_with('v') {
        Ok(version.to_string())
    } else {
        Ok(format!("v{version}"))
    }
}

fn extract_tag(text: &str) -> Option<&str> {
    let key = "\"tag_name\"";
    let idx = text.find(key)?;
    let after = &text[idx + key.len()..];
    let colon = after.find(':')?;
    let mut val = after[colon + 1..].trim();
    val = val.trim_start_matches('"');
    val = val.trim_end_matches('"');
    val = val.trim_end_matches(',');
    Some(val)
}

pub fn download_toolchain(version: &str) -> Result<String, String> {
    let home = toolchain::swanup_home();
    let target = current_target()?;
    let tag = release_tag(version)?;
    let version_no_v = tag.strip_prefix('v').unwrap_or(&tag);
    let url = format!(
        "https://github.com/danielzanthosh/Swan/releases/download/{tag}/swan-{version_no_v}-{target}.tar.gz"
    );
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
    fs::create_dir_all(&bindir).map_err(|e| e.to_string())?;
    let gz = flate2::read::GzDecoder::new(&*bytes);
    let mut archive = tar::Archive::new(gz);
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path().map_err(|e| e.to_string())?;
        let comps: Vec<_> = path.components().collect();
        if comps.len() == 3
            && comps[0].as_os_str() == "swan"
            && comps[1].as_os_str() == "bin"
        {
            let name = comps[2].as_os_str().to_str().unwrap_or("");
            if name == "swan" || name == "swanc" {
                let out = bindir.join(name);
                let mut f = fs::File::create(&out).map_err(|e| e.to_string())?;
                std::io::copy(&mut entry, &mut f).map_err(|e| e.to_string())?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mut perms = f.metadata().map_err(|e| e.to_string())?.permissions();
                    perms.set_mode(0o755);
                    f.set_permissions(perms).map_err(|e| e.to_string())?;
                }
            }
        }
    }
    Ok(version_no_v.to_string())
}
