//! Links LLVM's wasm linker into `perry` (`src/embedded_wasm_ld.rs`) when the
//! `target-wasi` feature is on and static `lldWasm` + `lldCommon` are found:
//! in `$PERRY_LLD_DIR/{lib,include}`, else beside LLVM in
//! `$LLVM_SYS_221_PREFIX`. Without them `perry` still builds and a
//! `--target wasi --wasi-preview 1` link needs an external `wasm-ld`.

use std::path::PathBuf;

pub fn emit() {
    println!("cargo::rustc-check-cfg=cfg(perry_embedded_wasm_ld)");
    println!("cargo:rerun-if-env-changed=PERRY_LLD_DIR");
    println!("cargo:rerun-if-env-changed=LLVM_SYS_221_PREFIX");
    println!("cargo:rerun-if-changed=src/embedded_wasm_ld.cpp");
    if std::env::var_os("CARGO_FEATURE_TARGET_WASI").is_none() {
        return;
    }
    // Windows links LLVM as LLVM-C.dll with the /MD CRT (perry-codegen's
    // manifest); LLVM's static /MT libraries, which lld needs, cannot join it.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        return;
    }
    let llvm = std::env::var_os("LLVM_SYS_221_PREFIX").map(PathBuf::from);
    let Some(lld) = std::env::var_os("PERRY_LLD_DIR")
        .map(PathBuf::from)
        .or_else(|| llvm.clone())
    else {
        println!("cargo:warning=no lld built in: set PERRY_LLD_DIR or LLVM_SYS_221_PREFIX");
        return;
    };
    let lib = lld.join("lib");
    if !lib.join("liblldWasm.a").is_file() || !lib.join("liblldCommon.a").is_file() {
        println!(
            "cargo:warning=no lld built in: {} lacks liblldWasm.a and liblldCommon.a",
            lib.display()
        );
        return;
    }
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .include(lld.join("include"))
        .file("src/embedded_wasm_ld.cpp");
    if let Some(llvm) = llvm {
        build.include(llvm.join("include"));
    }
    build.compile("perry_embedded_wasm_ld");
    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-lib=static=lldWasm");
    println!("cargo:rustc-link-lib=static=lldCommon");
    println!("cargo:rustc-cfg=perry_embedded_wasm_ld");
}
