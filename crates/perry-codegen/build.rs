// The compiler realm table is generated once, by the build script of the
// leaf crate perry-realm-table (`perry_realm_table::REALM`), and read from there.
fn main() {
    if let Ok(output) = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
    {
        if output.status.success() {
            println!(
                "cargo:rustc-env=PERRY_BUILD_GIT_SHA={}",
                String::from_utf8_lossy(&output.stdout).trim()
            );
        }
    }
    let branch = std::process::Command::new("git")
        .args(["symbolic-ref", "-q", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned());
    for path in std::iter::once("HEAD").chain(branch.as_deref()) {
        if let Ok(output) = std::process::Command::new("git")
            .args(["rev-parse", "--git-path", path])
            .output()
        {
            if output.status.success() {
                println!(
                    "cargo:rerun-if-changed={}",
                    String::from_utf8_lossy(&output.stdout).trim()
                );
            }
        }
    }

    println!("cargo:rerun-if-env-changed=LLVM_SYS_221_PREFIX");
    println!("cargo:rerun-if-changed=src/wasm32/target_options.cpp");
    println!("cargo:rerun-if-changed=src/inprocess/unique_sections.cpp");
    let wasi = std::env::var_os("CARGO_FEATURE_TARGET_WASI").is_some();
    let inprocess = std::env::var_os("CARGO_FEATURE_LLVM_INPROCESS").is_some();
    if wasi || inprocess {
        let include = if let Some(prefix) = std::env::var_os("LLVM_SYS_221_PREFIX") {
            std::path::PathBuf::from(prefix).join("include")
        } else {
            let output = std::process::Command::new("llvm-config")
                .arg("--includedir")
                .output()
                .expect("llvm-config is required to locate the LLVM headers");
            assert!(output.status.success(), "llvm-config --includedir failed");
            std::path::PathBuf::from(String::from_utf8(output.stdout).unwrap().trim())
        };
        let mut build = cc::Build::new();
        build.cpp(true);
        // A system include: LLVM's headers trip -Wextra warnings that are not this crate's.
        match include.to_str() {
            Some(dir) if !build.get_compiler().is_like_msvc() => {
                build.flag("-isystem").flag(dir);
            }
            // MSVC, or a non-UTF-8 path `flag` cannot take: a plain include.
            _ => {
                build.include(&include);
            }
        }
        build
            .flag_if_supported("-std=c++17")
            .flag_if_supported("/std:c++17");
        if wasi {
            build.file("src/wasm32/target_options.cpp");
        }
        if inprocess {
            build.file("src/inprocess/unique_sections.cpp");
        }
        build.compile("perry_llvm_target_options");
    }

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let prefix = std::env::var_os("LLVM_SYS_221_PREFIX").unwrap_or_else(|| {
        panic!("LLVM_SYS_221_PREFIX must point to the LLVM 22 development archive on Windows")
    });
    let lib_dir = std::path::PathBuf::from(prefix).join("lib");
    if !lib_dir.join("LLVM-C.lib").is_file() {
        panic!("{} does not contain LLVM-C.lib", lib_dir.display());
    }

    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rustc-link-lib=dylib=LLVM-C");

    // LLVM's official Windows import library exports the per-target C
    // initializers but omits llvm-sys' aggregate/native C entry points.
    // Provide the small aggregate shim expected by Inkwell; Perry only enables
    // x86 and AArch64 in its Windows dependency configuration above.
    cc::Build::new()
        .file("src/inprocess/windows_llvm_init.cpp")
        .compile("perry_windows_llvm_init");
}
