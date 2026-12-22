#[path = "build/android_template.rs"]
mod android_template;

#[path = "build/archive_kinds.rs"]
mod archive_kinds;

#[path = "build/embedded_wasm_ld.rs"]
mod embedded_wasm_ld;

fn main() {
    android_template::emit().expect("failed to embed Android Gradle template");
    println!("cargo:rerun-if-changed=Cargo.toml");
    // CARGO_TARGET_DIR may place the compiler far from its source checkout.
    // Runtime discovery validates this hint before using it; release installs
    // can safely retain a path that no longer exists on the user's machine.
    let workspace =
        std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let workspace = workspace.canonicalize().expect("Perry workspace root");
    archive_kinds::emit(&workspace);
    embedded_wasm_ld::emit();
    println!(
        "cargo:rerun-if-changed={}",
        workspace.join("Cargo.toml").display()
    );
    println!(
        "cargo:rustc-env=PERRY_BUILD_WORKSPACE_ROOT={}",
        workspace.display()
    );

    // The triple this binary runs on. Its own libraries ship with it, so
    // the library search never looks for a target package for it, and
    // `perry target add` refuses it.
    println!(
        "cargo:rustc-env=PERRY_HOST_TRIPLE={}",
        std::env::var("TARGET").expect("cargo sets TARGET for build scripts")
    );

    // Homebrew's LLVM 23 names /opt/homebrew/lib/libz3.dylib in
    // `llvm-config --system-libs` and llvm-sys passes it to the link, so
    // `perry` recorded a load command for Homebrew's z3 although no LLVM code
    // it links calls Z3 (#16548). That binary does not start on a Mac without
    // Homebrew z3. Drop every dylib nothing references.
    if std::env::var_os("CARGO_CFG_TARGET_OS").as_deref() == Some(std::ffi::OsStr::new("macos")) {
        println!("cargo:rustc-link-arg-bin=perry=-Wl,-dead_strip_dylibs");
    }

    if std::env::var_os("CARGO_CFG_TARGET_OS").as_deref() != Some(std::ffi::OsStr::new("windows")) {
        return;
    }

    // Windows Explorer reads these fields from the executable's VERSIONINFO
    // resource. `WindowsResource::new` takes the file/product version from
    // CARGO_PKG_VERSION and the descriptive fields from Cargo.toml.
    winresource::WindowsResource::new()
        .compile()
        .expect("failed to compile perry.exe VERSIONINFO resource");
}
