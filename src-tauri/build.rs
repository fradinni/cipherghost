fn helper_version() -> Option<String> {
    let text = std::fs::read_to_string("../helper/Cargo.toml").ok()?;
    let mut in_package = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_package = t == "[package]";
        } else if in_package {
            if let Some((key, value)) = t.split_once('=') {
                if key.trim() == "version" {
                    return Some(value.trim().trim_matches('"').to_string());
                }
            }
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=../helper/Cargo.toml");
    let version = helper_version().unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap_or_default());
    println!("cargo:rustc-env=CIPHERGHOST_HELPER_VERSION={version}");
    tauri_build::build()
}
