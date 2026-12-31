use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let runtime_src = manifest_dir.join("../perry-runtime/src");
    let tables = perry_realm_gen::realm_codegen::generate(&runtime_src, &out)
        .expect("generate the compiler realm tables from the runtime's declarations");
    tables.write(&out).expect("write the compiler realm tables");
    println!("cargo:rustc-env=PERRY_REALM_TABLE_ID={}", tables.id());
}
