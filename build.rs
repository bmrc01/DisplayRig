use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=locales");
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/displayrig.ico");
    println!("cargo:rerun-if-changed=assets/displayrig-tray.ico");
    load_posthog_env();
    generate_source_allowlist();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        std::fs::write(
            out_dir.join("app-version.h"),
            format!(
                "#define APP_VERSION {major},{minor},{patch},0\n\
                 #define APP_VERSION_STRING \"{version}\"\n\
                 #define APP_DESCRIPTION \"{description}\"\n\
                 #define APP_PUBLISHER \"{publisher}\"\n",
                major = env!("CARGO_PKG_VERSION_MAJOR"),
                minor = env!("CARGO_PKG_VERSION_MINOR"),
                patch = env!("CARGO_PKG_VERSION_PATCH"),
                version = env!("CARGO_PKG_VERSION"),
                description = env!("CARGO_PKG_DESCRIPTION"),
                publisher = env!("CARGO_PKG_AUTHORS"),
            ),
        )
        .expect("write Windows version metadata");
        embed_resource::compile(
            "assets/app.rc",
            embed_resource::ParamsIncludeDirs([out_dir]),
        )
        .manifest_required()
        .expect("compile DisplayRig's Windows resources");
    }
}

/// Passes the PostHog settings in `.env` to `option_env!`. The build environment wins.
fn load_posthog_env() {
    println!("cargo:rerun-if-env-changed=POSTHOG_PROJECT_TOKEN");
    println!("cargo:rerun-if-env-changed=POSTHOG_HOST");
    println!("cargo:rerun-if-changed=.env");
    let Ok(env_file) = std::fs::read_to_string(".env") else {
        return;
    };
    for (key, value) in env_file.lines().filter_map(|line| line.split_once('=')) {
        let key = key.trim();
        if matches!(key, "POSTHOG_PROJECT_TOKEN" | "POSTHOG_HOST")
            && std::env::var_os(key).is_none()
        {
            let value = value.trim().trim_matches(['"', '\'']);
            println!("cargo:rustc-env={key}={value}");
        }
    }
}

/// Builds a compile-time allowlist of project-relative `.rs` source paths so
/// panic diagnostics only ever emit known repository paths.
fn generate_source_allowlist() {
    let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let mut paths = Vec::new();
    for root in ["src", "crates"] {
        let dir = manifest_dir.join(root);
        if dir.is_dir() {
            collect_rust_files(&manifest_dir, &dir, &mut paths);
        }
    }
    paths.sort();
    paths.dedup();

    let mut content = String::from("pub(crate) const ALLOWED_SOURCE_PATHS: &[&str] = &[\n");
    for path in &paths {
        content.push_str("    ");
        content.push_str(&format!("{path:?}"));
        content.push_str(",\n");
    }
    content.push_str("];\n");

    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("source-paths.rs"), content).expect("write source path allowlist");
}

fn collect_rust_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    if let Ok(rel_dir) = dir.strip_prefix(root) {
        println!(
            "cargo:rerun-if-changed={}",
            rel_dir.to_string_lossy().replace('\\', "/")
        );
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            if entry.file_name() == "target" {
                continue;
            }
            collect_rust_files(root, &path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs")
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}
