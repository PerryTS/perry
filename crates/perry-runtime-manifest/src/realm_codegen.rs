//! Typed compiler consumer of the runtime build producer's JSON artifact.
//! Included by the build script of the leaf crate perry-realm-table, never by
//! the runtime manifest crate: the one compiler table, read by codegen and wpfacts.
use crate::realm::RealmManifest;
use std::fmt::Write;
use std::path::Path;

pub fn generate(runtime_src: &Path, out: &Path) -> Result<RealmManifest, String> {
    let raw = perry_runtime_manifest::realm_source::generate(runtime_src, out)?;
    let start = std::time::Instant::now();
    let manifest: RealmManifest = serde_json::from_str(&raw.encode()).map_err(|e| e.to_string())?;
    manifest.validate()?;
    let mut rust = String::from("// Generated from source-owned runtime realm facts.\n");
    rust.push_str("pub const REALM_MANIFEST_VERSION: u32 = perry_runtime_manifest::realm_source::REALM_MANIFEST_VERSION;\n");
    rust.push_str("pub static REALM: &[crate::realm_manifest::RealmEntry] = &[\n");
    for d in &manifest.declarations {
        let module = d
            .module
            .as_ref()
            .map_or("None".into(), |m| format!("Some({m:?})"));
        let effects = crate::realm::emit::effects("crate::realm_manifest::", &d.effects);
        let own = format!(
            "&[{}]",
            d.properties
                .iter()
                .map(|p| p.emit_own("crate::realm_manifest::"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let value = d.value.as_ref().map_or("None".into(), |v| {
            format!(
                "Some(crate::realm_manifest::RealmOwnValue::{})",
                v.emit_own_value()
            )
        });
        writeln!(rust,"crate::realm_manifest::RealmEntry {{ name: {:?}, kind: crate::realm_manifest::RealmKind::{:?}, births: &{:?}, module: {}, facts: {:?}, effects: {effects}, own: {own}, proto: {:?}, value: {value} }},",d.name,d.kind,d.births,module,serde_json::to_string(d).unwrap(),d.prototype).unwrap();
    }
    rust.push_str("];\n");
    rust.push_str(&perry_runtime_manifest::realm_source::builtin_loads::emit(
        runtime_src,
    )?);
    // Owner decision 2026-11-24 (RTREAD): the global names the runtime reads
    // at run time, derived from its lookup sites (`realm_source::global_reads`).
    let reads = perry_runtime_manifest::realm_source::global_reads::read(runtime_src)?;
    rust.push_str("pub static RUNTIME_GLOBAL_READS: &[&str] = &[\n");
    let mut sites = String::new();
    for (name, at) in &reads.names {
        writeln!(rust, "    {name:?},").unwrap();
        for s in at {
            writeln!(sites, "{name}\t{s}").unwrap();
        }
    }
    rust.push_str("];\n");
    for (entry, names) in &reads.abi_readers {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        writeln!(sites, "abi-reader\t{entry}\t{}", names.join(",")).unwrap();
    }
    // PROCON5: the native-module namespace members the runtime reads by name
    // at run time, `(module, key)`, derived the same way
    // (`realm_source::global_reads::read_namespace`).
    let ns_reads = perry_runtime_manifest::realm_source::global_reads::read_namespace(runtime_src)?;
    rust.push_str("pub static RUNTIME_NAMESPACE_READS: &[(&str, &str)] = &[\n");
    for (name, at) in &ns_reads.names {
        let (module, key) = name
            .rsplit_once('.')
            .ok_or_else(|| format!("namespace read {name} has no module"))?;
        writeln!(rust, "    ({module:?}, {key:?}),").unwrap();
        for s in at {
            writeln!(sites, "namespace\t{name}\t{s}").unwrap();
        }
    }
    rust.push_str("];\n");
    for (entry, names) in &ns_reads.abi_readers {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        writeln!(sites, "namespace-abi-reader\t{entry}\t{}", names.join(",")).unwrap();
    }
    for f in &ns_reads.handed {
        writeln!(sites, "namespace-handed\t{f}").unwrap();
    }
    // RTOBJ25 S3: the realm-born objects the runtime reads no member of on
    // its own, with the containers whose `prototype` static they are
    // (`realm_source::global_reads::birth_holds`); every other birth's first
    // unclassified hold is listed in the sites file.
    let births =
        perry_runtime_manifest::realm_source::global_reads::birth_holds::read(runtime_src)?;
    rust.push_str("pub static RUNTIME_UNREAD_BIRTHS: &[(&str, &[&str])] = &[\n");
    for (name, h) in &births {
        if h.reads.is_empty() {
            let containers: Vec<&str> = h.containers.iter().map(String::as_str).collect();
            writeln!(rust, "    ({name:?}, &{containers:?}),").unwrap();
        } else {
            writeln!(sites, "birth-read\t{name}\t{}", h.reads[0]).unwrap();
        }
    }
    rust.push_str("];\n");
    std::fs::write(out.join("runtime-global-reads.tsv"), sites).map_err(|e| e.to_string())?;
    std::fs::write(out.join("realm_table.rs"), rust).map_err(|e| e.to_string())?;
    std::fs::write(
        out.join("realm-consume-time-ns"),
        start.elapsed().as_nanos().to_string(),
    )
    .map_err(|e| e.to_string())?;
    Ok(manifest)
}
