//! Встраивает app.manifest. Без него Windows не создаёт полупрозрачное окно внутри панели задач.
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("app.manifest");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", manifest.display());
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let (rc, obj) = (out.join("app.rc"), out.join("app.o"));
    std::fs::write(&rc, format!("1 24 \"{}\"\n", manifest.display().to_string().replace('\\', "/"))).unwrap();
    let ok = ["x86_64-w64-mingw32-windres", "windres"]
        .iter()
        .any(|w| Command::new(w).arg(&rc).arg("-o").arg(&obj).status().is_ok_and(|s| s.success()));
    assert!(ok, "нужен windres из MinGW, чтобы встроить app.manifest");
    println!("cargo:rustc-link-arg-bins={}", obj.display());
}
