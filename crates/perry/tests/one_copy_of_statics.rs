//! A linked program holds one copy of every Rust static.
//!
//! A staticlib is one final LTO: it makes the statics of every crate in it
//! private to the archive. When `node:net` was an archive of its own beside
//! the stdlib, a program linked two live copies of the state the two graphs
//! share: perry-ffi's parked handle ids (an exiting worker parked ids in one
//! copy, the collector drained the other), the native registration domains,
//! std's environment lock and thread-id counter. Both linkers accept that
//! silently, so this reads the linked program's own symbol table: the same
//! mangled static at two addresses is a second copy.

#![cfg(not(windows))]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use object::{Object, ObjectSection, ObjectSymbol, SectionKind};

/// One program per wrapper compiled into the stdlib archive
/// (`archive = "perry_stdlib"` in `well_known_bindings.toml`), plus the ones
/// that reach a wrapper without importing it.
const PROGRAMS: &[(&str, &str)] = &[
    (
        "net",
        "import * as net from 'node:net';\nnet.createServer(() => {}).listen(0);\n",
    ),
    (
        "tls",
        "import * as tls from 'node:tls';\ntls.connect(443, 'localhost');\n",
    ),
    (
        "http",
        "import * as http from 'node:http';\nhttp.createServer((q, s) => s.end()).listen(0);\n",
    ),
    (
        "https",
        "import * as https from 'node:https';\nhttps.get('https://localhost/');\n",
    ),
    ("websocket", "new WebSocket('ws://localhost:1/');\n"),
    (
        "zlib",
        "import * as zlib from 'node:zlib';\nconsole.log(zlib.gzipSync('x').length);\n",
    ),
    (
        "child_process",
        "import { spawn } from 'node:child_process';\nspawn('true').stdout.on('data', () => {});\n",
    ),
    (
        "net_worker",
        "import * as net from 'node:net';\nimport * as crypto from 'node:crypto';\n\
         import { Worker, isMainThread } from 'node:worker_threads';\n\
         crypto.createSign('RSA-SHA256');\n\
         if (isMainThread) { new Worker(new URL(import.meta.url)); net.createServer().listen(0); }\n",
    ),
];

fn link(dir: &Path, name: &str, source: &str) -> PathBuf {
    let entry = dir.join(format!("{name}.ts"));
    let output = dir.join(name);
    std::fs::write(&entry, source).expect("write entry");
    let compile = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .env("PERRY_KEEP_SYMBOLS", "1")
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&output)
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "{name}: perry compile failed\n{}\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    output
}

/// Every writable Rust static of the image and the addresses it is at. Mach-O
/// lists a thread-local twice under one name, its descriptor
/// (`__thread_vars`) and its initial image, so the `bool` keeps the
/// descriptors apart: two copies of the static are two descriptors.
fn writable_statics(program: &Path) -> BTreeMap<(String, bool), BTreeSet<u64>> {
    let data = std::fs::read(program).expect("read program");
    let image = object::File::parse(&*data).expect("parse program");
    let mut statics: BTreeMap<(String, bool), BTreeSet<u64>> = BTreeMap::new();
    for symbol in image.symbols().filter(|symbol| symbol.is_definition()) {
        let (Ok(name), Some(section)) = (symbol.name(), symbol.section_index()) else {
            continue;
        };
        let Ok(section) = image.section_by_index(section) else {
            continue;
        };
        if !matches!(
            section.kind(),
            SectionKind::Data
                | SectionKind::UninitializedData
                | SectionKind::Tls
                | SectionKind::UninitializedTls
                | SectionKind::TlsVariables
        ) || section.name().is_ok_and(|name| name.contains(".rel.ro"))
        {
            continue;
        }
        // Mach-O prefixes every name with `_`; ThinLTO suffixes a local it
        // promotes between codegen units with `.llvm.<module hash>`.
        let name = name
            .strip_prefix('_')
            .filter(|n| n.starts_with('_'))
            .unwrap_or(name);
        let name = name.split(".llvm.").next().unwrap_or(name);
        if name.starts_with("_R") || name.starts_with("_ZN") {
            statics
                .entry((
                    name.to_string(),
                    section.kind() == SectionKind::TlsVariables,
                ))
                .or_default()
                .insert(symbol.address());
        }
    }
    statics
}

#[test]
fn a_program_links_one_copy_of_every_static() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut failures = Vec::new();
    for (name, source) in PROGRAMS {
        let statics = writable_statics(&link(dir.path(), name, source));
        assert!(
            statics
                .keys()
                .any(|(name, _)| name.contains("perry_runtime")),
            "{name}: the program lists no perry_runtime static, so this check reads nothing"
        );
        for ((symbol, _), addresses) in &statics {
            if addresses.len() > 1 {
                failures.push(format!("{name}: {symbol} at {addresses:x?}"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "statics linked more than once (two Rust graphs in one program):\n{}",
        failures.join("\n")
    );
}

/// The wrappers are members of the archive every stdlib program links, so a
/// link root inside one (a bare `#[used]`) would put it in all of them.
#[test]
fn a_program_links_only_the_wrappers_it_imports() {
    let dir = tempfile::tempdir().expect("tempdir");
    for (name, source, wrappers) in [
        (
            "no_wrapper",
            "import * as crypto from 'node:crypto';\nconsole.log(crypto.randomUUID().length);\n",
            &[][..],
        ),
        (
            "net_alone",
            "import * as net from 'node:net';\nnet.createServer(() => {}).listen(0);\n",
            &["perry_ext_net"][..],
        ),
    ] {
        let data = std::fs::read(link(dir.path(), name, source)).expect("read program");
        let image = object::File::parse(&*data).expect("parse program");
        for krate in [
            "perry_ext_bcrypt",
            "perry_ext_http",
            "perry_ext_net",
            "perry_ext_ws",
            "perry_ext_zlib",
        ] {
            let linked: Vec<&str> = image
                .symbols()
                .filter(|symbol| symbol.is_definition())
                .filter_map(|symbol| symbol.name().ok())
                // A v0 name ends with the crate that instantiated a generic
                // of another crate: such a body is shared, not the wrapper's.
                .filter(|symbol| symbol.strip_suffix(krate).unwrap_or(symbol).contains(krate))
                .take(5)
                .collect();
            assert_eq!(
                wrappers.contains(&krate),
                !linked.is_empty(),
                "{name}: {krate} {linked:?}"
            );
        }
    }
}
