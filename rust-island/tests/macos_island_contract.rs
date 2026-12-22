use std::fs;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rust-island must reside inside didynamic root")
        .to_path_buf()
}

fn assert_balanced_swift_delimiters(path: &str, content: &str) {
    let mut braces: i32 = 0;
    let mut parens: i32 = 0;
    let mut in_line_comment = false;
    let mut in_string = false;
    let mut prev_backslash = false;

    let chars: Vec<char> = content.chars().collect();
    let mut idx = 0;
    while idx < chars.len() {
        let ch = chars[idx];
        if in_line_comment {
            if ch == '\n' {
                in_line_comment = false;
            }
            idx += 1;
            continue;
        }
        if in_string {
            if prev_backslash {
                prev_backslash = false;
            } else if ch == '\\' {
                prev_backslash = true;
            } else if ch == '"' {
                in_string = false;
            }
            idx += 1;
            continue;
        }
        if ch == '/' && idx + 1 < chars.len() && chars[idx + 1] == '/' {
            in_line_comment = true;
            idx += 2;
            continue;
        }
        if ch == '"' {
            in_string = true;
            idx += 1;
            continue;
        }
        match ch {
            '{' => braces += 1,
            '}' => braces -= 1,
            '(' => parens += 1,
            ')' => parens -= 1,
            _ => {}
        }
        assert!(braces >= 0, "Negative brace balance in {path}");
        assert!(parens >= 0, "Negative paren balance in {path}");
        idx += 1;
    }
    assert_eq!(braces, 0, "Unbalanced braces in {path}: {braces}");
    assert_eq!(parens, 0, "Unbalanced parens in {path}: {parens}");
}

fn assert_all_didynamic_modifiers_declared(combined_swift: &str) {
    let mut idx = 0;
    let bytes = combined_swift.as_bytes();
    while let Some(pos) = combined_swift[idx..].find(".didynamic") {
        let start = idx + pos + 1;
        let mut end = start;
        while end < bytes.len()
            && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_')
        {
            end += 1;
        }
        if end < bytes.len() && bytes[end] == b'(' {
            let name = &combined_swift[start..end];
            let decl = format!("func {name}(");
            assert!(
                combined_swift.contains(&decl),
                "Undefined Swift modifier .{name}(...) called without matching `{decl}` declaration"
            );
        }
        idx = end;
    }
}

#[test]
fn test_macos_black_island_and_dmg_workflow_contracts() {
    let root = repo_root();
    let macos_dir = root.join("macos-island");
    let pkg = fs::read_to_string(macos_dir.join("Package.swift"))
        .expect("macos-island/Package.swift must exist");
    assert!(pkg.contains("DidynamicMacIsland"));
    assert!(pkg.contains("DidynamicMacIslandTests"));
    assert!(!pkg.contains('\u{2014}'));

    let swift_rel_paths = [
        "Sources/DidynamicMacIsland/IslandDesign.swift",
        "Sources/DidynamicMacIsland/MetrolistLocalClient.swift",
        "Sources/DidynamicMacIsland/MacAgentClient.swift",
        "Sources/DidynamicMacIsland/IslandContentView.swift",
        "Sources/DidynamicMacIsland/DidynamicMacIslandApp.swift",
        "Tests/DidynamicMacIslandTests/IslandContractTests.swift",
    ];

    let mut combined_swift = String::new();
    for rel in swift_rel_paths {
        let full = macos_dir.join(rel);
        let src = fs::read_to_string(&full)
            .unwrap_or_else(|_| panic!("Missing macOS Swift source: {}", full.display()));
        assert!(
            !src.contains('\u{2014}'),
            "Forbidden em-dash in {}",
            full.display()
        );
        assert_balanced_swift_delimiters(rel, &src);
        combined_swift.push_str(&src);
        combined_swift.push('\n');
    }
    assert_all_didynamic_modifiers_declared(&combined_swift);

    for required_swift in [
        "@Namespace",
        "settings.properties",
        "127.0.0.1",
        "SecItemAdd",
        "Antigravity",
        "Claude",
        "Codex",
        "GPT",
        "Hermes",
        "didynamicIslandShell",
        "shellHex: RGBHex(0x000000)",
        "x-goog-api-key",
        ".onChange(of: model.expanded)",
    ] {
        assert!(
            combined_swift.contains(required_swift),
            "macOS SwiftUI island package missing required contract: {required_swift}"
        );
    }

    for forbidden in ["glassEffect", "ultraThinMaterial", "GlassEffectContainer", "LiquidGlassPalette"] {
        assert!(
            !combined_swift.contains(forbidden),
            "The Dynamic Island must stay solid black, found: {forbidden}"
        );
    }

    let wf_path = root
        .join(".github")
        .join("workflows")
        .join("build-macos-dmg.yml");
    let wf = fs::read_to_string(&wf_path)
        .expect(".github/workflows/build-macos-dmg.yml must exist");
    assert!(!wf.contains('\u{2014}'));
    for required_wf in [
        "macos-latest",
        "swift build -c release",
        "swift test",
        "DidynamicMacIsland",
        "Didynamic-macOS-universal-v0.1.0.dmg",
    ] {
        assert!(
            wf.contains(required_wf),
            "build-macos-dmg.yml missing required step: {required_wf}"
        );
    }
}
