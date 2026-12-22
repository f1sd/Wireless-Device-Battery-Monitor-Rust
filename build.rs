//! Встраивает app.manifest. Без него Windows не создаёт полупрозрачное окно внутри панели задач.
use std::{env, path::PathBuf, process::Command};

/// Драйверы BatteryHub и библиотеки Windows, которые им нужны.
fn drivers() {
    println!("cargo:rerun-if-changed=cpp");
    let mut b = cc::Build::new();
    b.cpp(true).opt_level_str("s").warnings(false);
    for d in ["cpp", "cpp/drivers"] {
        for f in std::fs::read_dir(d).unwrap() {
            let f = f.unwrap().path();
            if f.extension().is_some_and(|e| e == "cpp") {
                b.file(f);
            }
        }
    }
    for (k, v) in [("_WIN32_WINNT", "0x0A00"), ("WINVER", "0x0A00"), ("UNICODE", "1"), ("_UNICODE", "1")] {
        b.define(k, v);
    }
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        b.flag("/std:c++17").flag("/EHsc").flag("/utf-8").define("NOMINMAX", None).define("_CRT_SECURE_NO_WARNINGS", None);
    } else {
        // libstdc++ внутрь .exe, чтобы рядом не нужны были DLL.
        b.std("c++17").flag("-ffunction-sections").flag("-fdata-sections").cpp_link_stdlib(None);
    }
    b.compile("batteryhub_drivers");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        // Именно .a: rustc включает -Bdynamic, и -lstdc++ нашёл бы DLL.
        for l in ["stdc++", "winpthread", "gcc_eh", "gcc"] {
            println!("cargo:rustc-link-arg-bins=-l:lib{l}.a");
        }
        for l in ["mingwex", "msvcrt", "advapi32", "user32", "kernel32"] {
            println!("cargo:rustc-link-arg-bins=-l{l}");
        }
    }
    for l in ["hid", "setupapi", "cfgmgr32", "ole32", "oleaut32", "runtimeobject", "ws2_32", "winhttp", "bcrypt", "version", "bluetoothapis", "gdi32", "user32", "advapi32"] {
        println!("cargo:rustc-link-lib={l}");
    }
}

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    drivers();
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
