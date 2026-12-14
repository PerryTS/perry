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
    let git_path = |path: &str| {
        std::process::Command::new("git")
            .args(["rev-parse", "--git-path", path])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| std::path::PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
    };
    // Cargo treats a missing watched path as always changed, so a packed
    // branch ref (no loose file) would rebuild this crate on every build.
    // `logs/HEAD` moves on every commit, including one that recreates the
    // loose ref; `packed-refs` holds the value while the loose ref is absent.
    // Without a reflog only the missing loose ref can see that commit, so it
    // stays watched and the crate rebuilds every time.
    let reflog = git_path("logs/HEAD").filter(|p| p.exists());
    let loose = branch.as_deref().and_then(git_path);
    let loose_exists = loose.as_ref().is_some_and(|p| p.exists());
    let packed = (!loose_exists).then(|| git_path("packed-refs")).flatten();
    let loose = loose.filter(|_| loose_exists || reflog.is_none());
    for path in [
        git_path("HEAD").filter(|p| p.exists()),
        reflog,
        loose,
        packed.filter(|p| p.exists()),
    ]
    .into_iter()
    .flatten()
    {
        println!("cargo:rerun-if-changed={}", path.display());
    }

    println!("cargo:rerun-if-env-changed=LLVM_SYS_221_PREFIX");
    println!("cargo:rerun-if-env-changed=LLVM_SYS_231_PREFIX");
    println!("cargo:rerun-if-changed=src/wasm32/target_options.cpp");
    println!("cargo:rerun-if-changed=src/inprocess/unique_sections.cpp");
    println!("cargo::rustc-check-cfg=cfg(perry_llvm23)");
    let (llvm_major, llvm_config) = linked_llvm();
    if llvm_major == 23 {
        println!("cargo:rustc-cfg=perry_llvm23");
    }
    let prefix_var = format!("LLVM_SYS_{llvm_major}1_PREFIX");
    let wasi = std::env::var_os("CARGO_FEATURE_TARGET_WASI").is_some();
    let inprocess = std::env::var_os("CARGO_FEATURE_LLVM_INPROCESS").is_some();
    if wasi || inprocess {
        let include = if let Some(config) = &llvm_config {
            std::path::PathBuf::from(llvm_config_output(config, "--includedir"))
        } else if let Some(prefix) = std::env::var_os(&prefix_var) {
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

    let prefix = std::env::var_os(&prefix_var).unwrap_or_else(|| {
        panic!("{prefix_var} must point to the LLVM {llvm_major} development archive on Windows")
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

/// The LLVM major the `llvm-sys` dependency binds, and the `llvm-config` it
/// resolved. Each llvm-sys major declares its own `links` key, so exactly one
/// `DEP_LLVM_<major>_*` set is present.
/// llvm-sys accepts any NEWER LLVM than it binds; its Rust enums then
/// mis-type values that LLVM renumbered (LLVM 23 replaced opcode `LLVMBr`
/// with `LLVMUncondBr`/`LLVMCondBr`), so a mismatch is refused here.
fn linked_llvm() -> (u32, Option<String>) {
    for major in [23u32, 22] {
        if let Ok(config) = std::env::var(format!("DEP_LLVM_{major}_CONFIG_PATH")) {
            let version = llvm_config_output(&config, "--version");
            let found: u32 = version
                .split('.')
                .next()
                .and_then(|m| m.parse().ok())
                .unwrap_or(0);
            assert_eq!(
                found, major,
                "llvm-sys binds LLVM {major} but resolved {config} (LLVM {version}); \
                 set LLVM_SYS_{major}1_PREFIX to an LLVM {major} install"
            );
            return (major, Some(config));
        }
    }
    // `no-llvm-linking` (Windows) exports nothing; the pinned prefix decides.
    let major = if std::env::var_os("LLVM_SYS_231_PREFIX").is_some()
        && std::env::var_os("LLVM_SYS_221_PREFIX").is_none()
    {
        23
    } else {
        22
    };
    (major, None)
}

fn llvm_config_output(config: &str, arg: &str) -> String {
    let output = std::process::Command::new(config)
        .arg(arg)
        .output()
        .unwrap_or_else(|e| panic!("{config} {arg}: {e}"));
    assert!(output.status.success(), "{config} {arg} failed");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}
