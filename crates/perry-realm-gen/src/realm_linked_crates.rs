//! The crates whose sources can carry realm declarations: every workspace
//! crate linked into an archive together with `perry-runtime`, that is the
//! crates depending on it (transitively) and everything those crates link.
//! Compiler crates sit outside that graph, so editing them must not rerun
//! the runtime build script.
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::Path;

pub(crate) fn linked_crates(crates: &Path) -> Result<BTreeSet<OsString>, String> {
    // Not `crates` itself: cargo watches a directory by scanning every file in it.
    println!(
        "cargo:rerun-if-changed={}",
        crates.join("../Cargo.toml").display()
    );
    let mut packages = BTreeMap::new();
    for entry in std::fs::read_dir(crates).map_err(|e| e.to_string())? {
        let dir = entry.map_err(|e| e.to_string())?.path();
        let manifest = dir.join("Cargo.toml");
        if !manifest.is_file() {
            continue;
        }
        println!("cargo:rerun-if-changed={}", manifest.display());
        let cargo = std::fs::read_to_string(&manifest).map_err(|e| e.to_string())?;
        packages.insert(
            super::package_name(&cargo)?,
            (dir.file_name().unwrap().to_owned(), cargo),
        );
    }
    let deps: BTreeMap<&str, BTreeSet<&str>> = packages
        .iter()
        .map(|(name, (_, cargo))| (name.as_str(), linked_dependencies(cargo, &packages)))
        .collect();
    let mut linked = BTreeSet::from(["perry-runtime"]);
    while let Some(next) = deps
        .iter()
        .find(|(name, d)| !linked.contains(*name) && d.iter().any(|d| linked.contains(d)))
    {
        linked.insert(*next.0);
    }
    let mut stack: Vec<&str> = linked.iter().copied().collect();
    while let Some(name) = stack.pop() {
        for dep in &deps[name] {
            if linked.insert(*dep) {
                stack.push(dep);
            }
        }
    }
    Ok(linked
        .into_iter()
        .map(|name| packages[name].0.clone())
        .collect())
}

/// Workspace packages named as keys of `[dependencies]` or
/// `[target.<cfg>.dependencies]`; dev- and build-dependencies are never linked.
fn linked_dependencies<'a, V>(cargo: &str, packages: &'a BTreeMap<String, V>) -> BTreeSet<&'a str> {
    let mut linked = false;
    let mut deps = BTreeSet::new();
    for line in cargo.lines().map(str::trim) {
        if line.starts_with('[') {
            // Spacing and a trailing comment do not change the table; a dotted
            // `[dependencies.<name>]` table names its dependency in the header.
            let header: String = line
                .split('#')
                .next()
                .unwrap_or_default()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            let table = header.trim_start_matches('[').trim_end_matches(']');
            let (table, dotted) = match table.rsplit_once("dependencies.") {
                Some((prefix, name)) => (format!("{prefix}dependencies"), Some(name)),
                None => (table.to_string(), None),
            };
            linked = table == "dependencies"
                || table.starts_with("target.") && table.ends_with(".dependencies");
            if let Some((name, _)) = dotted
                .filter(|_| linked)
                .and_then(|n| packages.get_key_value(n))
            {
                deps.insert(name.as_str());
            }
            linked &= dotted.is_none();
        } else if linked {
            let key = line.split(['=', '.', ' ']).next().unwrap_or_default();
            if let Some((name, _)) = packages.get_key_value(key) {
                deps.insert(name.as_str());
            }
        }
    }
    deps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(crates: &Path) -> BTreeSet<String> {
        linked_crates(crates)
            .unwrap()
            .into_iter()
            .map(|n| n.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn workspace_graph_keeps_carriers_and_drops_compiler_crates() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let linked = names(crates);
        for carrier in [
            "perry-runtime",
            "perry-abi",
            "perry-stdlib",
            "perry-ext-http",
            "perry-ext-net",
        ] {
            assert!(
                linked.contains(carrier),
                "{carrier} missing from {linked:?}"
            );
        }
        for compiler in [
            "perry",
            "perry-codegen",
            "perry-hir",
            "perry-transform",
            "perry-wpfacts",
        ] {
            assert!(!linked.contains(compiler), "{compiler} must not be watched");
        }
    }

    #[test]
    fn dev_and_build_dependencies_do_not_link() {
        let root = std::env::temp_dir().join(format!("perry-linked-crates-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let write = |dir: &str, toml: &str| {
            std::fs::create_dir_all(root.join(dir)).unwrap();
            std::fs::write(root.join(dir).join("Cargo.toml"), toml).unwrap();
        };
        write(
            "perry-runtime",
            "[package]\nname = \"perry-runtime\"\n[dependencies]\nleaf.workspace = true\n",
        );
        write("leaf", "[package]\nname = \"leaf\"\n");
        write("helper", "[package]\nname = \"helper\"\n");
        write(
            "compiler",
            "[package]\nname = \"compiler\"\n[dependencies]\nleaf.workspace = true\n",
        );
        write(
            "binding",
            "[package]\nname = \"binding\"\n[target.'cfg(unix)'.dependencies]\nshim = { workspace = true, features = [\n  \"leaf/x\",\n] }\n[dependencies]\nhelper = \"1\"\n",
        );
        write(
            "shim",
            "[package]\nname = \"shim\"\n[dependencies]\nperry-runtime = { path = \"../perry-runtime\" }\n",
        );
        write(
            "tool",
            "[package]\nname = \"tool\"\n[dev-dependencies]\nperry-runtime.workspace = true\n[build-dependencies]\nshim.workspace = true\n",
        );
        let linked = names(&root);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(
            linked,
            ["binding", "helper", "leaf", "perry-runtime", "shim"]
                .map(String::from)
                .into()
        );
    }

    #[test]
    fn header_spellings_and_dotted_tables_link() {
        let root =
            std::env::temp_dir().join(format!("perry-linked-headers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let write = |dir: &str, toml: &str| {
            std::fs::create_dir_all(root.join(dir)).unwrap();
            std::fs::write(root.join(dir).join("Cargo.toml"), toml).unwrap();
        };
        write("perry-runtime", "[package]\nname = \"perry-runtime\"\n");
        write(
            "spaced",
            "[package]\nname = \"spaced\"\n[ dependencies ] # runtime\nperry-runtime.workspace = true\n",
        );
        write(
            "dotted",
            "[package]\nname = \"dotted\"\n[dependencies.perry-runtime]\nworkspace = true\n",
        );
        write(
            "cfg-dotted",
            "[package]\nname = \"cfg-dotted\"\n[target.'cfg(unix)'.dependencies.perry-runtime]\nworkspace = true\n",
        );
        write(
            "dev-dotted",
            "[package]\nname = \"dev-dotted\"\n[dev-dependencies.perry-runtime]\nworkspace = true\n",
        );
        let linked = names(&root);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(
            linked,
            ["cfg-dotted", "dotted", "perry-runtime", "spaced"]
                .map(String::from)
                .into()
        );
    }
}
