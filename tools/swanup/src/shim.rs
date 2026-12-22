use crate::toolchain;

pub fn run(binary: &str) -> Result<i32, String> {
    let args: Vec<String> = std::env::args().collect();
    let home = toolchain::swanup_home();
    let toolchain_ver = toolchain::resolve_active(&home)?;
    let tb = home
        .join("toolchains")
        .join(&toolchain_ver)
        .join("bin")
        .join(toolchain::binary_file_name(binary));
    if !tb.is_file() {
        return Err(format!(
            "toolchain `{toolchain_ver}` is missing `{binary}` binary (run `swanup install {toolchain_ver}`)"
        ));
    }
    let mut cmd = std::process::Command::new(tb);
    cmd.args(&args[1..]);
    let status = cmd.status().map_err(|e| e.to_string())?;
    Ok(status.code().unwrap_or(1))
}
