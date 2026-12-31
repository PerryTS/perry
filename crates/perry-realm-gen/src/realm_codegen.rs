//! Typed compiler consumer of the runtime build producer's JSON artifact.
//! Run by the build script of the leaf crate perry-realm-table: the one
//! compiler table, read by codegen and wpfacts.
use crate::realm_json::Value;
use crate::realm_source::{self, global_reads};
use perry_runtime_manifest::realm::{RealmDeclaration, RealmManifest, RealmStorageFacts};
use sha2::{Digest, Sha256};
use std::fmt::Write;
use std::path::Path;

/// The declaration as the compiler table carries it: without the file and line
/// it stands at, so that moving a declaration leaves the table as it is. The
/// runtime's own `realm-v1.json` keeps both. A layout that names no place was
/// not read from a declaration and is refused.
fn without_position(declaration: &RealmDeclaration) -> Result<RealmDeclaration, String> {
    let mut d = declaration.clone();
    d.source.clear();
    d.line = 0;
    if let Some(RealmStorageFacts::RuntimeLayout(layout)) = &mut d.storage {
        for variant in &mut layout.variants {
            if variant.source.is_empty() || variant.line == 0 {
                return Err(format!(
                    "runtime layout {} lacks declaration provenance",
                    layout.symbol
                ));
            }
            variant.source.clear();
            variant.line = 0;
        }
    }
    Ok(d)
}

/// The realm with the array literals of each declaration numbered from 0. The
/// reader names a literal by its offset in the source file, which moves with
/// every edit above it. The solver names a literal by its declaration's full
/// name and this number; `RealmManifest::validate` refuses a second
/// declaration of a name and a second literal of a number in one.
fn number_arrays(raw: &Value) -> Value {
    fn sites(value: &mut Value, visit: &mut dyn FnMut(&mut Value)) {
        match value {
            Value::Array(items) => {
                for item in items {
                    sites(item, visit);
                }
            }
            Value::Object(fields) => {
                if let Some(Value::Object(literal)) = fields.get_mut("array")
                    && literal.contains_key("items")
                    && let Some(site) = literal.get_mut("site")
                {
                    visit(site);
                }
                for field in fields.values_mut() {
                    sites(field, visit);
                }
            }
            _ => {}
        }
    }
    fn offset(site: &Value) -> usize {
        match site {
            Value::Number(offset) => offset.parse().expect("an array literal has an offset"),
            other => panic!("an array literal is at {other:?}"),
        }
    }
    let mut realm = raw.clone();
    if let Value::Object(fields) = &mut realm
        && let Some(Value::Array(declarations)) = fields.get_mut("declarations")
    {
        for declaration in declarations {
            let mut offsets = std::collections::BTreeSet::new();
            sites(declaration, &mut |site| {
                offsets.insert(offset(site));
            });
            sites(declaration, &mut |site| {
                let number = offsets.range(..offset(site)).count();
                *site = Value::Number(number.to_string());
            });
        }
    }
    realm
}

/// The compiler tables of one runtime source tree.
pub struct Tables {
    /// The files perry-realm-table includes: name and text.
    pub files: [(&'static str, String); 4],
    /// Where the runtime reads each global, for a person; no build input.
    sites: String,
}

impl Tables {
    /// The name of these tables: a SHA-256 over every file's name and text.
    /// The runtime archives carry it in their build stamp and perry carries the
    /// one of the tables it was built from, so that perry can refuse an archive
    /// whose built-ins are not the ones it knows.
    pub fn id(&self) -> String {
        let mut hasher = Sha256::new();
        for (name, text) in &self.files {
            // Some tables quote source text; a checkout with CRLF line ends
            // (Windows) has the same tables.
            let text = text.replace("\r\n", "\n");
            for part in [name.as_bytes(), text.as_bytes()] {
                hasher.update((part.len() as u64).to_le_bytes());
                hasher.update(part);
            }
        }
        let mut id = String::with_capacity(64);
        for byte in hasher.finalize() {
            write!(id, "{byte:02x}").unwrap();
        }
        id
    }

    pub fn write(&self, out: &Path) -> std::io::Result<()> {
        for (name, text) in &self.files {
            std::fs::write(out.join(name), text)?;
        }
        std::fs::write(out.join("runtime-global-reads.tsv"), &self.sites)
    }
}

/// Reads the declarations and derives the compiler tables from them.
pub fn generate(runtime_src: &Path, out: &Path) -> Result<Tables, String> {
    tables(&realm_source::generate(runtime_src, out)?, runtime_src)
}

/// The compiler tables of the realm `raw`, read from `runtime_src`. Both build
/// scripts call this: perry-realm-table's for the tables, perry-runtime's for
/// their id.
pub fn tables(raw: &Value, runtime_src: &Path) -> Result<Tables, String> {
    // Three independent readers of the same sources, each taking seconds.
    let (reads, ns_reads, births) = std::thread::scope(|scope| {
        let reads = reader(scope, || global_reads::read(runtime_src));
        let ns_reads = reader(scope, || global_reads::read_namespace(runtime_src));
        let births = reader(scope, || global_reads::birth_holds::read(runtime_src));
        (reads.join(), ns_reads.join(), births.join())
    });
    let done = "a reader of the runtime sources panicked";
    let (reads, ns_reads, births) = (
        reads.expect(done)?,
        ns_reads.expect(done)?,
        births.expect(done)?,
    );
    let error_rs = runtime_src.join("error.rs");
    let error_rs =
        std::fs::read_to_string(&error_rs).map_err(|e| format!("{}: {e}", error_rs.display()))?;
    let cteval = perry_runtime_manifest::cteval::read(runtime_src)?;
    let manifest: RealmManifest =
        serde_json::from_str(&number_arrays(raw).encode()).map_err(|e| e.to_string())?;
    manifest.validate()?;
    let mut rust = String::from("// Generated from source-owned runtime realm facts.\n");
    rust.push_str("pub const REALM_MANIFEST_VERSION: u32 = perry_runtime_manifest::realm::REALM_MANIFEST_VERSION;\n");
    rust.push_str("pub static REALM: &[crate::realm_manifest::RealmEntry] = &[\n");
    for d in &manifest.declarations {
        let module = d
            .module
            .as_ref()
            .map_or("None".into(), |m| format!("Some({m:?})"));
        let effects =
            perry_runtime_manifest::realm::emit::effects("crate::realm_manifest::", &d.effects);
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
        let facts = serde_json::to_string(&without_position(d)?).map_err(|e| e.to_string())?;
        writeln!(rust,"crate::realm_manifest::RealmEntry {{ name: {:?}, kind: crate::realm_manifest::RealmKind::{:?}, births: &{:?}, module: {}, facts: {:?}, effects: {effects}, own: {own}, proto: {:?}, value: {value} }},",d.name,d.kind,d.births,module,facts,d.prototype).unwrap();
    }
    rust.push_str("];\n");
    rust.push_str(&realm_source::builtin_loads::emit(runtime_src)?);
    // Owner decision 2026-11-24 (RTREAD): the global names the runtime reads
    // at run time, derived from its lookup sites (`realm_source::global_reads`).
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
    Ok(Tables {
        files: [
            ("realm_table.rs", rust),
            (
                "core_error_own.rs",
                realm_source::core_error_own_table(runtime_src)?,
            ),
            (
                "cteval_entries.rs",
                perry_runtime_manifest::cteval::table_rs(&cteval),
            ),
            (
                "stack_frame_methods.rs",
                realm_source::stack_frame_table(&error_rs)?,
            ),
        ],
        sites,
    })
}

/// Runs one reader on its own thread. The readers recurse over the runtime's
/// expressions, so the thread gets more than the 2 MiB default stack.
fn reader<'scope, T: Send + 'scope>(
    scope: &'scope std::thread::Scope<'scope, '_>,
    read: impl FnOnce() -> T + Send + 'scope,
) -> std::thread::ScopedJoinHandle<'scope, T> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn_scoped(scope, read)
        .expect("start a reader of the runtime sources")
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    /// A copy of the sources the generator reads, each file passed through
    /// `edit`; removed with the value.
    struct Sources(PathBuf);

    impl Sources {
        fn copy(name: &str, edit: impl Fn(&Path, String) -> String) -> Self {
            let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
            let crates = crates.canonicalize().unwrap();
            let root =
                std::env::temp_dir().join(format!("perry-realm-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let copy = Self(root);
            let to = copy.0.join("crates");
            std::fs::create_dir_all(&to).unwrap();
            std::fs::copy(crates.join("../Cargo.toml"), copy.0.join("Cargo.toml")).unwrap();
            for entry in std::fs::read_dir(&crates).unwrap() {
                let manifest = entry.unwrap().path().join("Cargo.toml");
                if manifest.is_file() {
                    let target = to.join(manifest.strip_prefix(&crates).unwrap());
                    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
                    std::fs::copy(&manifest, target).unwrap();
                }
            }
            let mut files = Vec::new();
            for name in crate::realm_source::linked_crates(&crates).unwrap() {
                let src = crates.join(name).join("src");
                if src.is_dir() {
                    crate::realm_source::source_files(&src, &mut files).unwrap();
                }
            }
            for file in files {
                let relative = file.strip_prefix(&crates).unwrap();
                let text = edit(relative, std::fs::read_to_string(&file).unwrap());
                let target = to.join(relative);
                std::fs::create_dir_all(target.parent().unwrap()).unwrap();
                std::fs::write(target, text).unwrap();
            }
            copy
        }

        fn tables(&self) -> super::Tables {
            let src = self.0.join("crates/perry-runtime/src");
            let out = self.0.join("out");
            std::fs::create_dir_all(&out).unwrap();
            super::generate(&src, &out).unwrap()
        }
    }

    impl Drop for Sources {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The first line two tables differ in, so that a failure names the entry
    /// instead of printing twelve megabytes twice.
    fn first_difference(a: &str, b: &str) -> Option<String> {
        if a == b {
            return None;
        }
        let differs = a.lines().zip(b.lines()).find(|(a, b)| a != b);
        let short = |s: &str| s.chars().take(200).collect::<String>();
        Some(differs.map_or("a table is longer".into(), |(a, b)| {
            format!("{}\n{}", short(a), short(b))
        }))
    }

    /// Moving every declaration down a line changes no table: the compiler
    /// must not rebuild for it. Fails when a table carries a line again.
    #[test]
    fn tables_do_not_depend_on_positions() {
        let plain = Sources::copy("plain", |_, text| text).tables();
        let moved = Sources::copy("moved", |_, text| format!("\n{text}")).tables();
        for ((name, plain), (_, moved)) in plain.files.iter().zip(&moved.files) {
            assert_eq!(first_difference(plain, moved), None, "{name}");
            assert!(!plain.contains("\\\"line\\\":"), "{name} names a line");
        }
        assert_eq!(plain.id(), moved.id());
    }

    /// A built-in's new member changes the tables and their id, so perry and an
    /// archive on two sides of that edit do not pass for a pair.
    #[test]
    fn a_new_member_changes_the_id() {
        const FILE: &str = "perry-runtime/src/object/global_this_tables.rs";
        const MEMBER: &str = "EPSILON = 2.220446049250313e-16;";
        let plain = Sources::copy("base", |_, text| text).tables();
        let member = Sources::copy("member", |path, text| {
            if path != Path::new(FILE) {
                return text;
            }
            assert_eq!(text.matches(MEMBER).count(), 1);
            text.replace(MEMBER, &format!("{MEMBER} PROBE = 5;"))
        })
        .tables();
        assert!(member.files[0].1.contains("PROBE"));
        assert_ne!(plain.id(), member.id());
        assert_eq!(plain.id().len(), 64);
    }
}
