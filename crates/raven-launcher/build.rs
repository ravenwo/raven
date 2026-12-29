#[path = "../raven-loader/winres.rs"]
mod winres;

use std::{env, fs, path::PathBuf};

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="1.0.0.0" processorArchitecture="*" name="Raven.Launcher" type="win32"/>
  <description>Raven for Discord Phoenix</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
</assembly>"#;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../raven-loader/winres.rs");
    println!("cargo:rerun-if-env-changed=RAVEN_PAYLOAD_DIR");
    winres::embed(
        winres::Kind::App,
        "Raven.exe",
        "Raven for Discord Phoenix",
        Some(MANIFEST),
    );

    let output = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"))
        .join("installer_payload.rs");
    let payload = env::var_os("RAVEN_PAYLOAD_DIR").map(PathBuf::from);
    if env::var_os("CARGO_FEATURE_INSTALLER").is_some() && payload.is_none() {
        panic!(
            "RavenInstaller must be built with RAVEN_PAYLOAD_DIR set by installer/build-windows.ps1"
        );
    }
    let mut source = String::new();

    if let Some(payload) = payload {
        println!("cargo:rerun-if-changed={}", payload.display());
        for (name, file) in [
            ("BOOTSTRAP", "RavenBootstrap.exe"),
            ("LOADER", "raven_loader.dll"),
        ] {
            let path = payload.join(file);
            if !path.is_file() {
                panic!("Raven installer payload is missing {}", path.display());
            }
            emit_resource(&mut source, name, &path);
        }

        let plugin_dir = payload.join("plugins");
        let mut plugins = fs::read_dir(&plugin_dir)
            .unwrap_or_else(|error| panic!("could not read {}: {error}", plugin_dir.display()))
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .extension()
                        .is_some_and(|ext| ext == "js" || ext == "wasm")
            })
            .collect::<Vec<_>>();
        plugins.sort();
        source.push_str("pub static PLUGINS: &[(&str, &[u8])] = &[\n");
        for path in plugins {
            println!("cargo:rerun-if-changed={}", path.display());
            emit_blob(&mut source, &path);
        }
        source.push_str("];\n");

        // Themes the installer puts in Raven's themes folder (Liquid Glass).
        let theme_dir = payload.join("themes");
        println!("cargo:rerun-if-changed={}", theme_dir.display());
        let mut themes = fs::read_dir(&theme_dir)
            .unwrap_or_else(|error| {
                panic!(
                    "could not read {}: {error} (build the payload with installer/build-windows.ps1)",
                    theme_dir.display()
                )
            })
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "css"))
            .collect::<Vec<_>>();
        themes.sort();
        if themes.is_empty() {
            panic!(
                "Raven installer payload has no theme files in {} (build the payload with installer/build-windows.ps1)",
                theme_dir.display()
            );
        }
        source.push_str("pub static THEMES: &[(&str, &[u8])] = &[\n");
        for path in themes {
            println!("cargo:rerun-if-changed={}", path.display());
            emit_blob(&mut source, &path);
        }
        source.push_str("];\n");
    } else {
        source.push_str(
            "pub static BOOTSTRAP: &[u8] = &[];\npub static LOADER: &[u8] = &[];\npub static PLUGINS: &[(&str, &[u8])] = &[];\npub static THEMES: &[(&str, &[u8])] = &[];\n",
        );
    }

    fs::write(output, source).expect("write embedded installer payload declarations");
}

/// Emits one `("file name", include_bytes!(...))` entry of an embedded file list.
fn emit_blob(source: &mut String, path: &std::path::Path) {
    let name = path
        .file_name()
        .expect("payload file has a name")
        .to_string_lossy();
    source.push_str(&format!(
        "    ({name:?}, include_bytes!({:?})),\n",
        path.canonicalize()
            .unwrap_or_else(|error| panic!("could not resolve {}: {error}", path.display()))
            .to_string_lossy()
    ));
}

fn emit_resource(source: &mut String, name: &str, path: &std::path::Path) {
    let path = path
        .canonicalize()
        .unwrap_or_else(|error| panic!("could not resolve {}: {error}", path.display()));
    source.push_str(&format!(
        "pub static {name}: &[u8] = include_bytes!({:?});\n",
        path.to_string_lossy()
    ));
}
