#[allow(dead_code)] // The schema also declares the compiler-only borrowed table row.
#[path = "../perry-runtime-manifest/src/realm.rs"]
mod realm;
#[path = "../perry-runtime-manifest/src/realm_codegen.rs"]
mod realm_codegen;

fn main() {
    let manifest_dir = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let frames = manifest_dir.join("../perry-runtime/src/error.rs");
    println!("cargo:rerun-if-changed={}", frames.display());
    let source = std::fs::read_to_string(frames).expect("read structured stack factory");
    let methods = perry_runtime_manifest::realm_source::stack_frame_table(&source)
        .expect("derive structured stack method values");
    std::fs::write(out.join("stack_frame_methods.rs"), methods).expect("write stack method table");
    let core_error_own = perry_runtime_manifest::realm_source::core_error_own_table(
        &manifest_dir.join("../perry-runtime/src"),
    )
    .expect("derive the own properties core-error producers declare");
    std::fs::write(out.join("core_error_own.rs"), core_error_own)
        .expect("write core error own table");
    let runtime_src = manifest_dir.join("../perry-runtime/src");
    let cteval = perry_runtime_manifest::cteval::read(&runtime_src)
        .expect("read the runtime cteval! declarations");
    std::fs::write(
        out.join("cteval_entries.rs"),
        perry_runtime_manifest::cteval::table_rs(&cteval),
    )
    .expect("write cteval entry list");
    realm_codegen::generate(&manifest_dir.join("../perry-runtime/src"), &out)
        .expect("generate compiler realm table from runtime declarations");
}
