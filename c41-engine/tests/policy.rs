use std::fs;
use std::path::{Path, PathBuf};

fn crate_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path.file_name().and_then(|name| name.to_str()) == Some("target") {
                continue;
            }
            collect_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn strip_line_comment(line: &str) -> &str {
    line.split("//").next().unwrap_or(line)
}

fn token_present(text: &str, token: &str) -> bool {
    let bytes = text.as_bytes();
    let token_bytes = token.as_bytes();
    let mut index = 0;
    while index + token_bytes.len() <= bytes.len() {
        if &bytes[index..index + token_bytes.len()] == token_bytes {
            let before = index
                .checked_sub(1)
                .and_then(|position| bytes.get(position));
            let after = bytes.get(index + token_bytes.len());
            let boundary = |byte: Option<&u8>| match byte {
                Some(value) => !(value.is_ascii_alphanumeric() || *value == b'_'),
                None => true,
            };
            if boundary(before) && boundary(after) {
                return true;
            }
        }
        index += 1;
    }
    false
}

#[test]
fn crate_has_an_allowed_pure_rust_dependency_set() {
    let manifest = fs::read_to_string(crate_root().join("Cargo.toml")).unwrap();
    let mut in_dependencies = false;
    let mut dependencies = Vec::new();
    for raw in manifest.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            in_dependencies = line == "[dependencies]";
            assert!(
                line != "[build-dependencies]",
                "build scripts and native build dependencies are not allowed"
            );
            continue;
        }
        if in_dependencies && !line.is_empty() && !line.starts_with('#') {
            let name = line.split('=').next().unwrap().trim().to_string();
            dependencies.push(name);
        }
    }
    assert_eq!(
        dependencies,
        vec![
            "fax".to_string(),
            "flate2".to_string(),
            "sha2".to_string(),
            "weezl".to_string(),
            "zune-jpeg".to_string(),
        ]
    );
    let lower = manifest.to_lowercase();
    for forbidden in [
        "lightcraft",
        "craft-develop",
        "craft_develop",
        "build.rs",
        "cc =",
        "bindgen",
        "metal",
    ] {
        assert!(
            !lower.contains(forbidden),
            "forbidden crate manifest entry: {forbidden}"
        );
    }
}

#[test]
fn crate_has_no_platform_code_or_forbidden_languages() {
    let root = crate_root();
    let lib = fs::read_to_string(root.join("src/lib.rs")).unwrap();
    assert!(
        lib.contains("#![forbid(unsafe_code)]"),
        "lib.rs must forbid unsafe code"
    );

    let mut files = Vec::new();
    collect_files(&root.join("src"), &mut files);
    collect_files(&root.join("tests"), &mut files);
    assert!(!files.is_empty());
    for path in files {
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("");
        assert!(
            !matches!(
                extension,
                "c" | "cc" | "cpp" | "cxx" | "h" | "hpp" | "m" | "mm" | "swift" | "metal"
            ),
            "engine crate contains non-Rust source: {}",
            path.display()
        );
        if extension != "rs" || path.ends_with("tests/policy.rs") {
            continue;
        }
        let source = fs::read_to_string(&path).unwrap();
        for (number, raw) in source.lines().enumerate() {
            let line = strip_line_comment(raw);
            let location = format!("{}:{}", path.display(), number + 1);
            assert!(!token_present(line, "unsafe"), "unsafe code at {location}");
            let lower = line.to_lowercase();
            for token in [
                "lightcraft",
                "craft_develop",
                "metal",
                "coregraphics",
                "coreimage",
                "objc",
                "extern \"c\"",
                "std::os::",
            ] {
                assert!(
                    !lower.contains(token),
                    "forbidden platform or foreign token {token} at {location}: {line}"
                );
            }
            for platform in ["target_os", "target_arch", "windows", "unix"] {
                let needle = format!("cfg({platform}");
                let needle_any = format!("cfg(any({platform}");
                assert!(
                    !line.contains(&needle) && !line.contains(&needle_any),
                    "platform conditional at {location}: {line}"
                );
            }
        }
    }
}
