use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn find_webview2_loader(dir: &Path, depth: usize) -> Option<PathBuf> {
    if depth == 0 || !dir.exists() {
        return None;
    }
    let direct_x64 = dir.join("x64").join("WebView2Loader.dll");
    if direct_x64.is_file() {
        return Some(direct_x64);
    }
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name.contains("webview2-com-sys") || name.starts_with("index.crates.io") || name == "out" || depth > 2 {
                if let Some(found) = find_webview2_loader(&p, depth - 1) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=ui/index.html");
    println!("cargo:rerun-if-changed=ui/styles.css");
    println!("cargo:rerun-if-changed=ui/app.js");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));

    // Locate x64/WebView2Loader.dll from webview2-com-sys build output or cargo registry
    let build_root = out_dir.parent().and_then(|p| p.parent());
    let mut loader_src = build_root.and_then(|b| find_webview2_loader(b, 3));
    if loader_src.is_none() {
        if let Ok(cargo_home) = env::var("CARGO_HOME") {
            let reg_src = PathBuf::from(cargo_home).join("registry").join("src");
            loader_src = find_webview2_loader(&reg_src, 3);
        }
    }

    if let Some(src) = loader_src {
        // Copy next to target/<profile>/*.exe (and deps/ for cargo test)
        if let Some(profile_dir) = out_dir.ancestors().nth(3) {
            let _ = fs::copy(&src, profile_dir.join("WebView2Loader.dll"));
            let deps_dir = profile_dir.join("deps");
            if deps_dir.is_dir() {
                let _ = fs::copy(&src, deps_dir.join("WebView2Loader.dll"));
            }
        }
        // Copy into ../island/WebView2Loader.dll
        if let Some(workspace_root) = manifest_dir.parent() {
            let island_dir = workspace_root.join("island");
            let _ = fs::create_dir_all(&island_dir);
            let _ = fs::copy(&src, island_dir.join("WebView2Loader.dll"));
        }
    }
}
