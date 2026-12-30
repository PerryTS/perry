// The compiler realm table is generated once, by the build script of the
// leaf crate perry-realm-table (`perry_realm_table::REALM`), and read from there.
fn main() {
    if let Ok(output) = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        && output.status.success()
    {
        println!(
            "cargo:rustc-env=PERRY_BUILD_GIT_SHA={}",
            String::from_utf8_lossy(&output.stdout).trim()
        );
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

    println!("cargo:rerun-if-env-changed=LLVM_SYS_231_PREFIX");
    println!("cargo:rerun-if-changed=src/wasm32/target_options.cpp");
    println!("cargo:rerun-if-changed=src/inprocess/unique_sections.cpp");
    println!("cargo:rerun-if-changed=src/inprocess/inline_frames.cpp");
    println!("cargo:rerun-if-changed=src/inprocess/cpu_features.cpp");
    println!("cargo:rerun-if-changed=src/inprocess/loop_reduce.cpp");
    println!("cargo:rerun-if-changed=src/inprocess/dead_words.cpp");
    println!("cargo:rerun-if-changed=src/inprocess/dead_words.h");
    let llvm_config = linked_llvm();
    let prefix_var = "LLVM_SYS_231_PREFIX";
    let wasi = std::env::var_os("CARGO_FEATURE_TARGET_WASI").is_some();
    let inprocess = std::env::var_os("CARGO_FEATURE_LLVM_INPROCESS").is_some();
    if wasi || inprocess {
        let include = if let Some(config) = &llvm_config {
            std::path::PathBuf::from(llvm_config_output(config, "--includedir"))
        } else if let Some(prefix) = std::env::var_os(prefix_var) {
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
            // LLVM's C++ API: a Windows host links LLVM-C.dll, which has none.
            if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
                build.file("src/inprocess/inline_frames.cpp");
                build.file("src/inprocess/cpu_features.cpp");
                build.file("src/inprocess/loop_reduce.cpp");
                build.file("src/inprocess/dead_words.cpp");
            }
        }
        build.compile("perry_llvm_target_options");
    }

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let prefix = std::env::var_os(prefix_var).unwrap_or_else(|| {
        panic!("{prefix_var} must point to the LLVM 23 development archive on Windows")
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

/// The `llvm-config` llvm-sys 231 resolved, checked to be LLVM 23.
/// llvm-sys itself never picks an older LLVM, which keeps out release/22.x and
/// its miscompile of integer SUB reductions that LoopUnroll splits into
/// parallel accumulators (LLVM #210957, fixed in every 23.1 release). It
/// accepts any NEWER LLVM, whose renumbered enums its Rust types would then
/// mis-type (as 23 did to 22's `LLVMBr`), so a newer major is refused here.
/// `no-llvm-linking` (Windows) exports no `DEP_LLVM_23_*`; there
/// `LLVM_SYS_231_PREFIX` names the install.
fn linked_llvm() -> Option<String> {
    let config = std::env::var("DEP_LLVM_23_CONFIG_PATH").ok()?;
    let version = llvm_config_output(&config, "--version");
    let found: u32 = version
        .split('.')
        .next()
        .and_then(|m| m.parse().ok())
        .unwrap_or(0);
    assert_eq!(
        found, 23,
        "llvm-sys binds LLVM 23 but resolved {config} (LLVM {version}); \
         set LLVM_SYS_231_PREFIX to an LLVM 23 install"
    );
    Some(config)
}

fn llvm_config_output(config: &str, arg: &str) -> String {
    let output = std::process::Command::new(config)
        .arg(arg)
        .output()
        .unwrap_or_else(|e| panic!("{config} {arg}: {e}"));
    assert!(output.status.success(), "{config} {arg} failed");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}
