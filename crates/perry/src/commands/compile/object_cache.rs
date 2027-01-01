//! Per-module on-disk object file cache + key derivation.
//!
//! Tier 2.1 follow-up (v0.5.340) — extracts the V2.2 codegen cache
//! family from `compile.rs`. Three concerns clustered here because
//! they all relate to the `<cache_dir>/objects/<target>/<key>.o`
//! cache layout (where `cache_dir` defaults to
//! `<project_root>/node_modules/.cache/perry`):
//!
//! 1. **`djb2_hash`** + **`Djb2Hasher`** — a fast non-crypto hash
//!    used both for the cache-key field hasher and by other parts
//!    of `perry`. Mirrored algorithmically by
//!    `perry_hir::stable_hash::Djb2Hasher` (issue #686) so the HIR
//!    fingerprint and the cache key share one hash family.
//! 2. **`compute_object_cache_key`** — turns
//!    `(CompileOptions, hir_hash, perry_version)` into a stable
//!    16-hex-digit cache key. As of #686 the second input is a
//!    deterministic fingerprint of the post-transform HIR (computed
//!    via `perry_hir::stable_hash::hash_module`) instead of the raw
//!    source-bytes hash, so formatter-only and comment-only edits
//!    that lower to identical HIR reuse the cached `.o`.
//! 3. **`ObjectCache`** — the `lookup_path` / `lookup` / `store`
//!    surface used by the rayon codegen workers. Atomic (tmp + rename)
//!    writes, silent IO-error degradation, lock-free shared `&self`
//!    access (each cache key is per-module so writes never conflict).

use super::compile_env::{COMPILE_ENV_VARS, compile_env_value as object_cache_env_value};

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use perry_parser::reads::AskPath;

mod build_id;

pub fn djb2_hash(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 5381;
    for b in bytes {
        hash = hash.wrapping_mul(33).wrapping_add(*b as u64);
    }
    hash
}

/// `PERRY_OBJECT_CACHE_BUILD_ID=<up to 16 hex digits>` pins the build id
/// component of the object-cache key. A compiler built from a runtime-only
/// branch can then reuse the objects a sibling build cached under the same
/// HIR and options (relink workflows: ~3 min link instead of a 40 min
/// codegen of a 13 MB bundle). Codegen changes still miss through the
/// `hir`/option fields, and other realm tables through `realm_table`; an
/// unparsable value is ignored.
fn pinned_build_id(raw: Option<String>) -> Option<u64> {
    raw.and_then(|v| u64::from_str_radix(v.trim(), 16).ok())
}

/// Identity of the running `perry` executable, computed once per process: the
/// id its linker gave it ([`build_id`]), or a hash of the whole file where the
/// image carries none.
///
/// `CARGO_PKG_VERSION` only invalidates the cache on a version bump; during
/// HIR/codegen pass development the version usually doesn't move between
/// rebuilds, so identical-source modules served stale `.o` files compiled
/// against the old pass output (issue #544 — ~45 min of phantom-bug
/// debugging). Folding a hash of the perry binary itself into the key means
/// any `cargo build -p perry-codegen` (or `perry-transform`, `perry-hir`,
/// or any dep that gets baked into the perry executable) produces a new
/// build id and the cache invalidates correctly.
///
/// The executable links no runtime code (`tests/runtime_decoupled.rs` gates
/// it), so a runtime-only edit leaves this id unchanged. What codegen reads
/// from the runtime is the GC effects table, whose digest is its own key
/// field (`gc_effects`): such an edit misses exactly when a table row changes.
///
/// Failure modes degrade silently: if `current_exe()` or the read fails,
/// returns 0 and we fall back to the version-only behavior — at worst the
/// user is back to the pre-fix status quo, never worse.
pub(super) fn perry_build_id() -> u64 {
    static BUILD_ID: OnceLock<u64> = OnceLock::new();
    *BUILD_ID.get_or_init(|| {
        if let Some(pinned) = pinned_build_id(std::env::var("PERRY_OBJECT_CACHE_BUILD_ID").ok()) {
            return pinned;
        }
        if let Some(id) = build_id::linker_build_id() {
            return djb2_hash(&id);
        }
        std::env::current_exe()
            .ok()
            .and_then(|p| fs::read(&p).ok())
            .map(|bytes| djb2_hash(&bytes))
            .unwrap_or(0)
    })
}

/// The running compiler as its linker named it: read from the loaded image, so
/// no file is opened. `None` when the image carries no such name.
pub(super) fn linker_build_id() -> Option<String> {
    build_id::linker_build_id().map(perry_codec::hex::encode)
}

/// Directory holding Perry's on-disk caches for a project. Precedence:
/// `--cache-dir` → `PERRY_CACHE_DIR` → perry.toml `[perry] cacheDir` →
/// package.json `perry.cacheDir` → default
/// `<project_root>/node_modules/.cache/perry` (the find-cache-dir
/// convention used by babel-loader / eslint / etc.). Relative overrides
/// resolve against `project_root`.
///
/// This is a pure function: the caller reads the env var + package.json and
/// passes the merged override in, so the resolver is race-free and unit-
/// testable. Pass `None` for `override_dir` to get the default location.
pub fn resolve_cache_dir(project_root: &Path, override_dir: Option<&Path>) -> PathBuf {
    match override_dir {
        Some(dir) if dir.is_absolute() => dir.to_path_buf(),
        Some(dir) => project_root.join(dir),
        None => project_root
            .join("node_modules")
            .join(".cache")
            .join("perry"),
    }
}

/// Choose the cache-dir override from the three non-CLI sources, applying
/// the non-CLI half of [`resolve_cache_dir`]'s precedence:
/// `PERRY_CACHE_DIR` env var → perry.toml `[perry] cacheDir` → package.json
/// `perry.cacheDir`. The first non-empty candidate wins; later (lower-
/// precedence) candidates are only consulted when the higher ones are absent.
///
/// Pure function over the already-read candidate strings, so the precedence
/// is unit-testable without touching the filesystem or process env. The CLI
/// flag layers on top of this result in the caller (`--cache-dir` wins over
/// everything), so it isn't an input here.
pub fn pick_cache_dir_override(
    env: Option<&str>,
    toml: Option<&str>,
    pkg: Option<&str>,
) -> Option<PathBuf> {
    [env, toml, pkg]
        .into_iter()
        .flatten()
        .find(|s| !s.is_empty())
        .map(PathBuf::from)
}

/// Read the project's cache-dir override from the environment, perry.toml,
/// and package.json, applying the non-CLI half of [`resolve_cache_dir`]'s
/// precedence: `PERRY_CACHE_DIR` env var → perry.toml `[perry] cacheDir` →
/// package.json `perry.cacheDir`. Walks up from `project_root` to find the
/// nearest `perry.toml` / `package.json` so it behaves like the rest of the
/// compile pipeline's config discovery. Returns `None` when no source sets a
/// path, leaving the default.
pub fn cache_dir_override(project_root: &Path) -> Option<PathBuf> {
    let env = std::env::var("PERRY_CACHE_DIR").ok();
    let toml = perry_toml_cache_dir(project_root);
    let pkg = package_json_cache_dir(project_root);
    pick_cache_dir_override(env.as_deref(), toml.as_deref(), pkg.as_deref())
}

/// Read `[perry] cacheDir` from the nearest `perry.toml` walking up from
/// `project_root`. Returns `None` when no `perry.toml` is found or the key is
/// absent. Mirrors the perry.toml walk used by the strict-eval config block.
fn perry_toml_cache_dir(project_root: &Path) -> Option<String> {
    let mut dir = project_root.to_path_buf();
    loop {
        let candidate = dir.join("perry.toml");
        if candidate.ask_exists() {
            return perry_parser::reads::read_to_string(&candidate)
                .ok()
                .and_then(|s| s.parse::<toml::Table>().ok())
                .and_then(|table| {
                    table
                        .get("perry")
                        .and_then(|v| v.as_table())
                        .and_then(|t| t.get("cacheDir"))
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                });
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// Read `perry.cacheDir` from the nearest `package.json` walking up from
/// `project_root`. Returns `None` when no `package.json` is found or the key
/// is absent.
fn package_json_cache_dir(project_root: &Path) -> Option<String> {
    let mut dir = project_root.to_path_buf();
    loop {
        let candidate = dir.join("package.json");
        if candidate.ask_exists() {
            return perry_parser::reads::read_to_string(&candidate)
                .ok()
                .and_then(|content| serde_json::from_str::<serde_json::Value>(&content).ok())
                .and_then(|pkg| {
                    pkg.get("perry")
                        .and_then(|p| p.get("cacheDir"))
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                });
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// Streaming djb2 accumulator so multi-part keys don't have to build a
/// giant intermediate `String`. Feed field bytes with a separator between
/// logical fields and the resulting hash is stable across runs as long as
/// the feed order is stable.
#[derive(Clone)]
struct Djb2Hasher {
    state: u64,
}

impl Djb2Hasher {
    fn new() -> Self {
        Self { state: 5381 }
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.state = self.state.wrapping_mul(33).wrapping_add(*b as u64);
        }
    }
    /// Feed a named field: "<name>=<value>\x1f".
    fn field(&mut self, name: &str, value: &str) {
        static DEBUG_KEY_FIELDS: OnceLock<bool> = OnceLock::new();
        if *DEBUG_KEY_FIELDS
            .get_or_init(|| std::env::var("PERRY_CACHE_DEBUG_KEY").as_deref() == Ok("1"))
        {
            eprintln!("cache-key-field {name}={value:?}");
        }
        self.write(name.as_bytes());
        self.write(b"=");
        self.write(value.as_bytes());
        self.write(b"\x1f");
    }
    fn finish(self) -> u64 {
        self.state
    }
}

fn stable_type_key(ty: &perry_hir::types::Type) -> String {
    format!("{:016x}", perry_hir::stable_hash::hash_type(ty))
}

/// Compute the on-disk object cache key for one module.
///
/// Design contract: the key must change whenever any input that affects
/// the bytes `compile_module` returns changes, and must be stable across
/// runs otherwise. We serialize every field of `CompileOptions` that the
/// codegen reads, sort every map/set so HashMap iteration order doesn't
/// leak in, preserve declaration order for lists where the order itself
/// is meaningful (topological init order, FFI wrapper order), and mix
/// in the module's HIR fingerprint (#686) and the perry version.
///
/// `hir_hash` is `perry_hir::stable_hash::hash_module(&Module)`, computed
/// per-module inside the rayon job after every HIR-mutating pass has
/// run — see compile.rs's main per-module closure for the call site.
/// Replacing the previous source-bytes hash with the HIR hash means
/// formatter-only / comment-only / quote-style edits that lower to the
/// same final HIR reuse the cached `.o`. Behavior changes still produce
/// a different HIR and miss the cache as before.
///
/// We also mix in environment inputs read at compile time that are not part
/// of `CompileOptions`. `compile_env::COMPILE_ENV_VARS` is the authority
/// shared with the build cache, including contract and proof negative controls.
/// PATH is the one exception: the object key hashes the external `opt` and
/// `clang` that emit the object, if any (`object_tools`), while the build
/// cache, whose linker finds more tools on PATH, still hashes PATH itself.
///
/// NOT captured in the key: the host CPU. By default (`PERRY_TARGET_CPU`
/// unset) `compile_ll_to_object` passes the target triple's fixed baseline
/// (`-march=x86-64-v3`, `-mcpu=apple-m1`, or nothing), so the emitted `.o`
/// does not depend on the build machine, and an explicit baseline
/// (`--march x86-64-v2` / `[build] march`, #6125) is keyed via the
/// `PERRY_TARGET_CPU` env field. The one exception is the explicit opt-in
/// `--march native` / `PERRY_TARGET_CPU=native`: its objects bake in the
/// build machine's instruction set under the key `native`, so a cache
/// written that way must not be shared across machines with different CPUs
/// (rsync, NFS, Docker bind-mount), or the result can SIGILL. The default
/// `node_modules/.cache/perry` is inside the already-gitignored
/// `node_modules/`.
///
/// Cross-platform non-determinism (Mach-O LC_UUID, PE TimeDateStamp,
/// codesigning) affects the *linked binary*, not the object file — so
/// a per-module `.o` cache can reuse bytes across runs as long as LLVM
/// itself emits deterministic object code, which it does by default.
fn section_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// A non-entry module that calls no app-identity builtin keeps the default
/// identity, so its cache key does not follow the entry's output name (#17458).
pub fn drop_unread_app_identity(opts: &mut perry_codegen::CompileOptions, hir: &perry_hir::Module) {
    if opts.is_entry_module || perry_codegen::module_reads_app_identity(hir) {
        return;
    }
    let d = perry_codegen::AppMetadata::default();
    let app = &mut opts.app_metadata;
    app.version = d.version;
    app.build_number = d.build_number;
    app.bundle_id = d.bundle_id;
    app.app_group = d.app_group;
    app.update_config = d.update_config;
}

/// The compiler's switches and tools, as every object key of a build begins:
/// read and hashed once for all its modules.
#[derive(Clone)]
pub(crate) struct ObjectEnv(Djb2Hasher);

impl ObjectEnv {
    /// As the environment is now. The facts pass sets some of the switches, so
    /// a build takes this after it.
    pub(super) fn now() -> Self {
        Self::of(object_cache_env_value)
    }

    fn of(env_var: impl FnMut(&str) -> Option<String>) -> Self {
        Self::of_tables(env_var, perry_codegen::realm_manifest::REALM_TABLE_ID)
    }

    /// `realm_table`: the id of the realm tables codegen reads, the one
    /// `runtime_compat` compares the archives with. The build id covers them
    /// only while `PERRY_OBJECT_CACHE_BUILD_ID` does not pin it.
    fn of_tables(env_var: impl FnMut(&str) -> Option<String>, realm_table: &str) -> Self {
        let mut h = Djb2Hasher::new();
        h.field("realm_table", realm_table);
        // Version the shared-list serialization so pre-unification cache entries
        // cannot hit. Hash names and distinguish absence from a present empty value.
        h.field("compile_env_format", "shared-lossless-v1");
        // Object emission reads PATH only when it runs an external `opt` and
        // `clang`; the key hashes the tools found instead, so a wrapper that
        // prepends its own directories (`perf`, `time`) reuses every object.
        h.field(
            "object_tools",
            perry_codegen::linker::object_toolchain_key(),
        );
        for (name, value) in keyed_env(env_var) {
            h.field(name, &value);
        }
        Self(h)
    }
}

/// What decides an object's bytes besides its LLVM input, for
/// [`perry_codegen::unit_cache::UnitStore::open`]: this compiler, the external
/// tools it runs and every switch it reads. `None` when the running compiler
/// cannot be identified: nothing else would then tell its objects from those of
/// another build with the same version.
pub fn unit_store_identity(perry_version: &str) -> Option<String> {
    (perry_build_id() != 0)
        .then(|| unit_store_identity_with_env(perry_version, object_cache_env_value))
}

fn unit_store_identity_with_env(
    perry_version: &str,
    env_var: impl FnMut(&str) -> Option<String>,
) -> String {
    let mut identity = format!(
        "v={perry_version}\nbuild_id={:016x}\nobject_tools={}\n",
        perry_build_id(),
        perry_codegen::linker::object_toolchain_key()
    );
    for (name, value) in keyed_env(env_var) {
        identity.push_str(&format!("{name}={value}\n"));
    }
    identity
}

/// The switches as object identities hash them. PATH is absent: it reaches an
/// object only through the tools it finds (`object_toolchain_key`).
fn keyed_env(
    mut env_var: impl FnMut(&str) -> Option<String>,
) -> impl Iterator<Item = (&'static str, String)> {
    COMPILE_ENV_VARS
        .iter()
        .filter(|name| **name != "PATH")
        .map(move |name| {
            let value = match env_var(name) {
                Some(value) => format!("set:{value}"),
                None => "unset".to_owned(),
            };
            (*name, value)
        })
}

/// Replay freshness uses the normal complete lowering key, excluding only
/// instrumentation/reporting switches that capture and replay intentionally vary.
pub(super) fn typed_feedback_lowering_key(
    opts: &perry_codegen::CompileOptions,
    hir_hash: u64,
    version: &str,
) -> u64 {
    let mut opts = opts.clone();
    opts.emit_ir_only = false;
    opts.verify_native_regions = false;
    let env = ObjectEnv::of(|name| {
        if matches!(
            name,
            "PERRY_TYPED_FEEDBACK" | "PERRY_TYPED_FEEDBACK_TRACE" | "PERRY_VERIFY_NATIVE_REGIONS"
        ) {
            None
        } else {
            object_cache_env_value(name)
        }
    });
    compute_object_cache_key(&env, &opts, hir_hash, version)
}

#[cfg(test)]
fn compute_object_cache_key_with_env(
    opts: &perry_codegen::CompileOptions,
    hir_hash: u64,
    perry_version: &str,
    env_var: impl FnMut(&str) -> Option<String>,
) -> u64 {
    compute_object_cache_key(&ObjectEnv::of(env_var), opts, hir_hash, perry_version)
}

pub fn compute_object_cache_key(
    env: &ObjectEnv,
    opts: &perry_codegen::CompileOptions,
    hir_hash: u64,
    perry_version: &str,
) -> u64 {
    let ObjectEnv(mut h) = env.clone();

    // Perry version.
    h.field("v", perry_version);
    // Build id of the running perry binary (issue #544). Hashed once per
    // process; see `perry_build_id` for rationale. The version field above
    // is not enough during HIR/codegen pass development because the version
    // doesn't usually move between rebuilds.
    h.field("build_id", &format!("{:016x}", perry_build_id()));
    h.field("ir_only", if opts.emit_ir_only { "1" } else { "0" });
    // #10399: a program that constructs a `worker_threads` Worker emits its
    // module-init guards and module-global slots thread-local. That changes
    // the IR of EVERY module, not just the worker's, so an object cached from
    // a worker-free build must never be served to a build that has one.
    h.field(
        "worker_tls_globals",
        if opts.program_has_worker { "1" } else { "0" },
    );
    // The entry module's `main` registers every worker entry of the program
    // and arms the built-in-member guard with the program's direct calls.
    if opts.is_entry_module {
        h.field(
            "direct_builtin_members",
            &perry_hir::builtin_write_flag::direct_members(),
        );
        h.field(
            "worker_entries",
            &format!("{:?}", perry_codegen::worker_entries()),
        );
        // The entry's `main` carries the descriptors of the runtime layouts
        // in R, so R is part of its key.
        h.field(
            "realm_reach",
            &format!("{:?}", opts.program_facts.realm_reach),
        );
    }
    // Both values change objects outside the module containing the launch.
    h.field(
        "thread_literal_tls",
        if opts.program_has_thread_agents {
            "1"
        } else {
            "0"
        },
    );
    // Immutable-global transfer (perry-codegen codegen/global_transfer.rs)
    // changes every eligible binding's storage, reads and initializer in
    // modules that never launch a thread; versioned with its runtime ABI.
    h.field(
        "thread_global_transfer",
        if opts.program_has_thread_agents && !opts.program_has_worker {
            "leaf-v1"
        } else {
            "0"
        },
    );
    // First prefix is the callback owner, so order changes the launch symbol
    // and which module defines the graph body even with unchanged membership.
    // Module identity is already in the HIR hash; no additional owner flag is
    // needed. Hash the full ordered vector for owner and graph invalidation.
    h.field(
        "thread_literal_modules",
        &format!("{:?}", opts.thread_literal_module_prefixes),
    );
    // Design step 4 (DESIGN 7.2): the static ShapeIds this module's code
    // embeds as immediates. A cached object is reused exactly when every id
    // it embeds is unchanged.
    h.field("static_shape_ids", &format!("{:?}", opts.static_shape_ids));
    // The seed sidecar's line format: an entry of another format is a miss.
    h.field("static_seed_format", perry_codegen::STATIC_SEED_FORMAT);
    h.field(
        "program_class_shape_ids",
        &format!("{:?}", opts.program_class_shape_ids),
    );
    // A contract build's claims about the classes this module defines.
    h.field(
        "contract_section",
        &format!(
            "{}:{:016x}",
            opts.program_facts.contract_section.len(),
            section_hash(&opts.program_facts.contract_section)
        ),
    );
    // A verification build checks every claim at its site, used or not.
    h.field(
        "verification",
        &format!(
            "{:?}{:?}",
            opts.program_facts.verification_sites, opts.program_facts.verification_native
        ),
    );
    h.field(
        "dynamic_code_reach",
        &format!("{:?}", opts.program_facts.dynamic_code_reach),
    );
    // The layout plan, the class layouts, the prototype census, the shadow
    // writes and the program facts are not here: a module depends on the answers it asked them, which
    // its entry keeps (`object_cache::reads`).
    // The runtime call-effect table decides which calls become statepoints,
    // leaf-marked calls and plain calls rather than invokes: a module
    // compiled under another table is a different object.
    h.field("gc_effects", &format!("{:016x}", opts.gc_effects.digest()));
    // #11394: a module's method calls lower differently when ANY module in the
    // program writes that method name onto a builtin prototype.
    h.field(
        "patched_proto_methods",
        &perry_codegen::program_patched_proto_methods().join("|"),
    );
    h.field(
        "array_chain",
        &perry_codegen::program_array_chain_facts_key(),
    );
    h.field("proto_exports", &perry_codegen::program_proto_exports_key());
    // A module's native-module namespaces and wrapper calls lower differently
    // depending on which library the compile routes each module to.
    h.field(
        "native_routing",
        &perry_codegen::program_native_routing_key(),
    );
    // #5247: `--debug-symbols` flips per-call `js_set_call_location` emission,
    // which changes the emitted IR (and `.o` bytes). Without this in the key,
    // toggling the flag would serve the previously-cached object and the
    // source locations would silently not appear.
    h.field("dbgloc", if opts.debug_locations { "1" } else { "0" });
    // #10073: `--platform bun` lets tail calls drop their callers' frames.
    h.field(
        "ptc",
        if perry_codegen::program_proper_tail_calls() {
            "1"
        } else {
            "0"
        },
    );
    h.field(
        "growing_strings_off",
        if perry_codegen::program_growing_strings_off() {
            "1"
        } else {
            "0"
        },
    );
    // `--record-function-order` instruments every function and
    // `--function-order` moves listed ones into ranked sections; both change
    // the emitted object (`perry_codegen::function_order`).
    h.field(
        "function_layout",
        &perry_codegen::program_function_layout_key(),
    );
    h.field(
        "verify_native_regions",
        if opts.verify_native_regions { "1" } else { "0" },
    );
    h.field(
        "disable_buffer_fast_path",
        if opts.disable_buffer_fast_path {
            "1"
        } else {
            "0"
        },
    );

    // HIR fingerprint (issue #686). Computed by
    // `perry_hir::stable_hash::hash_module` over the post-transform HIR
    // that `compile_module` actually consumes.
    h.field("hir", &format!("{:016x}", hir_hash));

    // Target + top-level shape.
    h.field("tgt", opts.target.as_deref().unwrap_or("host"));
    h.field("out", &opts.output_type);
    h.field("unloadable", if opts.unloadable_image { "1" } else { "0" });
    h.field(
        "constfn_off",
        if opts.disable_constfn_shapes {
            "1"
        } else {
            "0"
        },
    );
    h.field("entry", if opts.is_entry_module { "1" } else { "0" });

    // Feature flags that round-trip through opts. These influence which
    // extern symbols the module refers to and which compile-time
    // constants it bakes in.
    h.field("stdlib", if opts.needs_stdlib { "1" } else { "0" });
    h.field("ui", if opts.needs_ui { "1" } else { "0" });
    h.field("gh", if opts.needs_geisterhand { "1" } else { "0" });
    h.field("gh_port", &opts.geisterhand_port.to_string());
    // Fast-math flag flips per-instruction `reassoc` emission
    // in `perry-codegen`, which produces different LLVM IR (and therefore
    // different `.o` bytes) for the same TS source. Without this in the
    // key, `perry --fast-math foo.ts` after a default `perry foo.ts` would
    // serve the previously-cached non-fast-math `.o` and the flag would
    // appear to do nothing.
    h.field("fmath", if opts.fast_math { "1" } else { "0" });
    // Floating-point contraction is intentionally separate from broad
    // fast-math reassociation; toggling it changes emitted FMFs and must
    // invalidate cached objects independently.
    h.field("fpctr", opts.fp_contract_mode.as_str());
    h.field("app_version", &opts.app_metadata.version);
    h.field(
        "app_build_number",
        &opts.app_metadata.build_number.to_string(),
    );
    h.field("app_bundle_id", &opts.app_metadata.bundle_id);
    h.field(
        "app_group",
        opts.app_metadata.app_group.as_deref().unwrap_or(""),
    );
    // The embedded `perry.update` blob changes the ENTRY module's IR — it adds
    // a string constant and a startup call — so it has to be part of the key.
    // Without it, adding `perry.update` to a project and rebuilding serves the
    // cached entry object from before, and the binary ships with no update
    // check while the build reports success. Same class as `dbgloc` and
    // `fmath` above.
    h.field(
        "update_config",
        opts.app_metadata.update_config.as_deref().unwrap_or(""),
    );
    // The entry path is baked into `main` and changes `process.argv[1]`.
    // Without it, moving an otherwise-identical project could reuse an entry
    // object containing the old checkout's source path.
    h.field(
        "entry_source_path",
        opts.app_metadata.entry_source_path.as_deref().unwrap_or(""),
    );
    // Every source module retains its path in a stack-frame info.
    h.field(
        "module_source_path",
        opts.app_metadata
            .module_source_path
            .as_deref()
            .unwrap_or(""),
    );
    // The declared format decides the entry's tick/microtask checkpoint.
    h.field(
        "entry_declared_esm",
        match opts.app_metadata.entry_declared_esm {
            Some(true) => "esm",
            Some(false) => "cjs",
            None => "",
        },
    );
    // Provider installs are calls baked into the entry prologue (#10428):
    // adding a `require('net')` elsewhere must not reuse an entry without it.
    h.field(
        "native_provider_installs",
        &opts.app_metadata.native_provider_installs.join("|"),
    );
    h.field(
        "text_rule",
        opts.app_metadata.text_rule.as_deref().unwrap_or(""),
    );
    h.field(
        "imported_const_owners",
        &format!("{:?}", opts.app_metadata.imported_const_owners),
    );
    h.field(
        "may_take_uncaught",
        if opts.app_metadata.may_take_uncaught {
            "1"
        } else {
            "0"
        },
    );

    // Ordered lists (order is significant — topological init, FFI index,
    // bundled extension order, etc.)
    h.field(
        "non_entry_prefixes",
        &opts.non_entry_module_prefixes.join("|"),
    );
    h.field("mod_init_names", &opts.native_module_init_names.join("|"));
    // Issue #753: eager/deferred split. The set membership controls
    // which `<prefix>__init` calls main emits eagerly, so the entry
    // module's `.o` bytes change when a target module moves between
    // Eager and Deferred classifications (e.g. a new dynamic
    // `import()` site appears that's the ONLY path to a previously-
    // statically-reached module).
    {
        let mut v: Vec<&String> = opts.deferred_module_prefixes.iter().collect();
        v.sort();
        h.field(
            "deferred_prefixes",
            &v.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("|"),
        );
    }
    h.field("init_deps", &opts.module_init_deps.join("|"));
    let requests: Vec<_> = opts
        .module_requests
        .iter()
        .map(|(prefix, deferred)| format!("{prefix}:{}", u8::from(*deferred)))
        .collect();
    h.field("defer_async_deps", &requests.join("|"));
    h.field("defer_readiness", &opts.module_deferred_readiness.join("|"));
    let mut deferred_names: Vec<_> = opts.deferred_namespace_imports.iter().cloned().collect();
    deferred_names.sort();
    h.field("deferred_namespaces", &deferred_names.join("|"));
    h.field(
        "async_modules",
        if opts.program_has_tla { "1" } else { "0" },
    );
    h.field(
        "async_graph",
        if opts.module_graph_has_tla { "1" } else { "0" },
    );
    h.field(
        "loader_hooks",
        if opts.program_may_register_loader_hooks {
            "1"
        } else {
            "0"
        },
    );
    // Issue #842: side-effect-only dynamic-import targets emit a
    // `@__perry_ns_<prefix>` global + populator regardless of
    // `namespace_entries`. Toggling this flag changes the emitted IR
    // (one extra global + populator call), so the cache key must
    // include it.
    h.field(
        "dyn_target",
        if opts.is_dynamic_import_target {
            "1"
        } else {
            "0"
        },
    );
    // Moves the populator ahead of the module's dependencies and body.
    h.field(
        "import_call_target",
        if opts.is_import_call_target { "1" } else { "0" },
    );
    h.field(
        "cjs_ns",
        if opts.namespace_adopts_cjs_exports {
            "1"
        } else {
            "0"
        },
    );
    {
        let mut v: Vec<&String> = opts.js_module_specifiers.iter().collect();
        v.sort();
        h.field(
            "js_specs",
            &v.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("|"),
        );
    }
    {
        let mut v: Vec<&(String, String)> = opts.bundled_extensions.iter().collect();
        v.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut buf = String::new();
        for (path, prefix) in v {
            buf.push_str(path);
            buf.push('@');
            buf.push_str(prefix);
            buf.push('|');
        }
        h.field("bundled_ext", &buf);
    }
    {
        let mut v: Vec<_> = opts.native_library_functions.iter().collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        let mut buf = String::new();
        for (name, params, ret) in v {
            buf.push_str(name);
            buf.push(':');
            for (idx, param) in params.iter().enumerate() {
                if idx > 0 {
                    buf.push(',');
                }
                buf.push_str(&param.to_string());
            }
            buf.push_str("->");
            buf.push_str(&ret.to_string());
            buf.push('|');
        }
        h.field("native_libs", &buf);
    }

    // Enabled features — sort for stability; Vec iteration is fine but
    // the upstream computation could reorder in future.
    {
        let mut v: Vec<&String> = opts.enabled_features.iter().collect();
        v.sort();
        h.field(
            "features",
            &v.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(","),
        );
    }

    // Namespace imports.
    {
        let mut v: Vec<&String> = opts.namespace_imports.iter().collect();
        v.sort();
        h.field(
            "ns_imports",
            &v.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(","),
        );
    }

    // The self-namespace flag moves the populator from the tail of `__init` to
    // before the body, so it changes the emitted IR and must key the cache.
    h.field(
        "self_ns",
        if opts.namespace_self_import { "1" } else { "0" },
    );

    // The owning namespace module can differ from all member origins (barrels).
    {
        let mut values: Vec<_> = opts.namespace_source_prefixes.iter().collect();
        values.sort_by(|a, b| a.0.cmp(b.0));
        let value = values
            .iter()
            .map(|(local, prefix)| format!("{local}={prefix}"))
            .collect::<Vec<_>>()
            .join(",");
        h.field("namespace_source_prefixes", &value);
    }

    // Import function prefixes (HashMap — MUST sort).
    {
        let mut v: Vec<(&String, &String)> = opts.import_function_prefixes.iter().collect();
        v.sort_by(|a, b| a.0.cmp(b.0));
        let s: String = v
            .iter()
            .map(|(k, vv)| format!("{}={}", k, vv))
            .collect::<Vec<_>>()
            .join(",");
        h.field("import_fn_prefixes", &s);
    }

    // `declare function` bindings: `--target web-runtime` calls them through the host.
    {
        let mut v: Vec<(&String, &String)> = opts.import_function_ffi_aliases.iter().collect();
        v.sort_by(|a, b| a.0.cmp(b.0));
        let s: String = v
            .iter()
            .map(|(k, vv)| format!("{}={}", k, vv))
            .collect::<Vec<_>>()
            .join(",");
        h.field("import_fn_ffi_aliases", &s);
    }

    // Issue #678: include the origin-name overrides in the cache key.
    // Without this, two builds where the same module imports the same
    // names but with different re-export shapes (e.g. a downstream
    // package renamed its barrel exports) would share a cached `.o` and
    // silently emit the stale symbol suffix.
    {
        let mut v: Vec<(&String, &String)> = opts.import_function_origin_names.iter().collect();
        v.sort_by(|a, b| a.0.cmp(b.0));
        let s: String = v
            .iter()
            .map(|(k, vv)| format!("{}={}", k, vv))
            .collect::<Vec<_>>()
            .join(",");
        h.field("import_fn_origin_names", &s);
    }

    // Issue #678 followup: V8-fallback specifier overrides — same rationale
    // as origin_names above. Two builds where the same TS module imports
    // the same names but the upstream package flipped between native and
    // V8 fallback must not share a cached `.o`.
    {
        let mut v: Vec<(&String, &String)> = opts.import_function_v8_specifiers.iter().collect();
        v.sort_by(|a, b| a.0.cmp(b.0));
        let s: String = v
            .iter()
            .map(|(k, vv)| format!("{}={}", k, vv))
            .collect::<Vec<_>>()
            .join(",");
        h.field("import_fn_v8_specifiers", &s);
    }
    // Issue #841: per-(local, submodule_key, export_name) so a flip
    // between named-import-from-submodule and any other resolution
    // invalidates the cached `.o`. Same shape as V8 specifiers above.
    {
        let mut v: Vec<(&String, &(String, String))> =
            opts.import_function_node_submodule.iter().collect();
        v.sort_by(|a, b| a.0.cmp(b.0));
        let s: String = v
            .iter()
            .map(|(k, (submod, name))| format!("{}={}:{}", k, submod, name))
            .collect::<Vec<_>>()
            .join(",");
        h.field("import_fn_node_submodule", &s);
    }
    // Issue #841 companion: per-local namespace-to-submodule mapping.
    {
        let mut v: Vec<(&String, &String)> = opts.namespace_node_submodules.iter().collect();
        v.sort_by(|a, b| a.0.cmp(b.0));
        let s: String = v
            .iter()
            .map(|(k, vv)| format!("{}={}", k, vv))
            .collect::<Vec<_>>()
            .join(",");
        h.field("namespace_node_submodules", &s);
    }
    // Issue #678 followup (namespace branch): per-local-namespace V8
    // specifier mapping. A flip between V8-fallback and native-compile
    // for the namespace-target module must invalidate the cached `.o`.
    {
        let mut v: Vec<(&String, &String)> = opts.namespace_v8_specifiers.iter().collect();
        v.sort_by(|a, b| a.0.cmp(b.0));
        let s: String = v
            .iter()
            .map(|(k, vv)| format!("{}={}", k, vv))
            .collect::<Vec<_>>()
            .join(",");
        h.field("namespace_v8_specifiers", &s);
    }
    // Issue #680: per-namespace member resolution. This is not reflected in
    // the consumer module's HIR, but it changes which external symbol a
    // namespace member call/property access targets.
    {
        let mut v: Vec<(&(String, String), &String)> =
            opts.namespace_member_prefixes.iter().collect();
        v.sort_by(|a, b| a.0.cmp(b.0));
        let s: String = v
            .iter()
            .map(|((ns, member), prefix)| format!("{}:{}={}", ns, member, prefix))
            .collect::<Vec<_>>()
            .join(",");
        h.field("namespace_member_prefixes", &s);
    }
    // Issue #5924: per-namespace origin-name resolution. Same rationale as
    // `namespace_member_prefixes` above — not reflected in the consumer
    // module's HIR, but changes the symbol suffix a namespace member
    // call/property access targets.
    {
        let mut v: Vec<(&(String, String), &String)> =
            opts.namespace_member_origin_names.iter().collect();
        v.sort_by(|a, b| a.0.cmp(b.0));
        let s: String = v
            .iter()
            .map(|((ns, member), origin)| format!("{}:{}={}", ns, member, origin))
            .collect::<Vec<_>>()
            .join(",");
        h.field("namespace_member_origin_names", &s);
    }

    // Producer contracts change the emitted signature even when local HIR is
    // unchanged (e.g. a foreign ancestor gained a constructor parameter).
    if !opts.constructor_param_counts.is_empty() {
        h.field(
            "constructor_param_counts",
            &format!("{:?}", opts.constructor_param_counts),
        );
    }

    // Imported classes — sort by name. Serialize every field that codegen
    // reads so a changed constructor arity or new method on a re-exported
    // class invalidates consumers.
    {
        let mut v: Vec<&perry_codegen::ImportedClass> = opts.imported_classes.iter().collect();
        v.sort_by(|a, b| {
            a.name
                .cmp(&b.name)
                .then(a.source_prefix.cmp(&b.source_prefix))
                .then(a.local_alias.cmp(&b.local_alias))
                .then(a.namespace.cmp(&b.namespace))
        });
        let mut buf = String::new();
        for c in v {
            buf.push_str(&format!(
                "{}@{}:ctor={}:own_ctor={}:instance_fields={}:parent={}:alias={}:id={}:fields={}:methods={}:method_arities={}|",
                c.name,
                c.source_prefix,
                c.constructor_param_count,
                if c.has_own_constructor { "1" } else { "0" },
                if c.has_instance_fields { "1" } else { "0" },
                c.parent_name.as_deref().unwrap_or(""),
                c.local_alias.as_deref().unwrap_or(""),
                c.source_class_id.map(|i| i.to_string()).unwrap_or_default(),
                c.field_names.join(","),
                c.method_names.join(","),
                c.method_param_counts
                    .iter()
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join(","),
            ));
            // Preserve pre-namespace cache keys byte-for-byte for ordinary
            // imported classes. Only namespace-owned bindings can generate
            // different code under the scoped registry fix, so only those
            // records need a new cache-key component.
            if let Some(namespace) = &c.namespace {
                buf.push_str(":namespace=");
                buf.push_str(namespace);
                buf.push('|');
            }
            // The fields the named list leaves out decide which named ones
            // have a slot here; a class without any keeps its key.
            if !c.unlisted_fields.is_empty() {
                buf.push_str(":unlisted=");
                for (before, field) in &c.unlisted_fields {
                    let name = match field {
                        perry_codegen::UnlistedField::Private(name) => name.as_str(),
                        perry_codegen::UnlistedField::WellKnownSymbol(symbol) => symbol,
                        perry_codegen::UnlistedField::Computed => "[]",
                    };
                    buf.push_str(&format!("{before}{name},"));
                }
                buf.push('|');
            }
            // #10484: the constructor's trailing-array layout decides how a
            // `new` site packs its arguments. Only constructors reading
            // `arguments` add a component, so other keys stay byte-identical.
            if c.constructor_has_synthetic_arguments {
                buf.push_str(":ctor_arguments=1:ctor_rest=");
                buf.push_str(if c.constructor_has_rest { "1" } else { "0" });
                buf.push('|');
            }
            if !c.constructor_reads_new_target {
                buf.push_str(":ctor_new_target=0|");
            }
            buf.push_str("method_rest=");
            buf.push_str(
                &c.method_has_rest
                    .iter()
                    .map(|b| if *b { "1" } else { "0" })
                    .collect::<Vec<_>>()
                    .join(","),
            );
            buf.push_str(":proven_this_methods=");
            let mut proven_this_methods = c.proven_this_method_names.clone();
            proven_this_methods.sort();
            buf.push_str(&proven_this_methods.join(","));
            buf.push_str(":proven_this_tower_methods=");
            let mut proven_this_tower_methods = c.proven_this_tower_method_names.clone();
            proven_this_tower_methods.sort();
            buf.push_str(&proven_this_tower_methods.join(","));
            buf.push_str(":method_synthetic_arguments=");
            buf.push_str(
                &c.method_has_synthetic_arguments
                    .iter()
                    .map(|b| if *b { "1" } else { "0" })
                    .collect::<Vec<_>>()
                    .join(","),
            );
            buf.push_str(":method_arguments_length_only=");
            buf.push_str(
                &c.method_arguments_length_only
                    .iter()
                    .map(|b| if *b { "1" } else { "0" })
                    .collect::<Vec<_>>()
                    .join(","),
            );
            buf.push_str(":static_fields=");
            buf.push_str(&c.static_field_names.join(","));
            buf.push_str(":static_methods=");
            buf.push_str(&c.static_method_names.join(","));
            buf.push_str(":method_return_types=");
            buf.push_str(
                &c.method_return_types
                    .iter()
                    .map(stable_type_key)
                    .collect::<Vec<_>>()
                    .join(","),
            );
            buf.push_str(":static_method_return_types=");
            buf.push_str(
                &c.static_method_return_types
                    .iter()
                    .map(stable_type_key)
                    .collect::<Vec<_>>()
                    .join(","),
            );
            buf.push_str(":static_method_arities=");
            buf.push_str(
                &c.static_method_param_counts
                    .iter()
                    .map(|count| count.to_string())
                    .collect::<Vec<_>>()
                    .join(","),
            );
            buf.push_str(":static_method_rest=");
            buf.push_str(
                &c.static_method_has_rest
                    .iter()
                    .map(|is_rest| if *is_rest { "1" } else { "0" })
                    .collect::<Vec<_>>()
                    .join(","),
            );
            buf.push_str(":static_method_user_rest=");
            buf.push_str(
                &c.static_method_has_user_rest
                    .iter()
                    .map(|is_user_rest| if *is_user_rest { "1" } else { "0" })
                    .collect::<Vec<_>>()
                    .join(","),
            );
            buf.push_str(":static_method_synthetic_arguments=");
            buf.push_str(
                &c.static_method_has_synthetic_arguments
                    .iter()
                    .map(|is_synthetic| if *is_synthetic { "1" } else { "0" })
                    .collect::<Vec<_>>()
                    .join(","),
            );
            buf.push_str(":getters=");
            buf.push_str(&c.getter_names.join(","));
            buf.push_str(":getter_return_types=");
            buf.push_str(
                &c.getter_return_types
                    .iter()
                    .map(stable_type_key)
                    .collect::<Vec<_>>()
                    .join(","),
            );
            buf.push_str(":setters=");
            buf.push_str(&c.setter_names.join(","));
            buf.push_str(":field_types=");
            buf.push_str(
                &c.field_types
                    .iter()
                    .map(stable_type_key)
                    .collect::<Vec<_>>()
                    .join(","),
            );
            // #7170 R2: these facts derive from producer HIR, not the
            // consumer HIR hashed by this cache entry. Keep them in the
            // ImportedClass record so proof + layout invalidate atomically.
            buf.push_str(":return_shape_imports=");
            let mut return_shape_imports = c.return_shape_imports.clone();
            return_shape_imports.sort();
            buf.push_str(&return_shape_imports.join(","));
            buf.push_str(":object_literal=");
            if let Some(object) = &c.object_literal {
                buf.push_str(&format!(
                    "{}@{}:{}:{}:{}:",
                    object.local_binding,
                    object.source_prefix,
                    object.source_export_name,
                    object.receiver_class_name,
                    object.source_global_id,
                ));
                buf.push_str(&format!("layout={:?}:", object.final_shape));
                let mut methods = object.methods.clone();
                methods.sort_by(|left, right| left.name.cmp(&right.name));
                for method in methods {
                    buf.push_str(&format!(
                        "{}={}/{}/{}/{};",
                        method.name,
                        method.func_id,
                        method.target,
                        method.param_count,
                        method.field_index
                    ));
                }
            }
            buf.push('|');
        }
        h.field("imported_classes", &buf);
    }

    // #8775 reverse-flow object candidates likewise affect modules that do
    // not import the producer and therefore are not covered by the imported
    // class/object fingerprint above.
    {
        let mut candidates: Vec<&perry_codegen::ObjectLiteralMethodCandidate> = opts
            .object_literal_method_candidates
            .values()
            .flatten()
            .collect();
        candidates.sort_by(|a, b| {
            a.method
                .name
                .cmp(&b.method.name)
                .then(a.method.param_count.cmp(&b.method.param_count))
                .then(a.source_prefix.cmp(&b.source_prefix))
                .then(a.source_global_id.cmp(&b.source_global_id))
                .then(a.method.func_id.cmp(&b.method.func_id))
        });
        let value = candidates
            .into_iter()
            .map(|candidate| {
                format!(
                    "{}/{}:{}@{}#{}:{}:{}:{}:{}:{}",
                    candidate.method.name,
                    candidate.method.param_count,
                    candidate.class_id,
                    candidate.source_prefix,
                    candidate.source_global_id,
                    candidate.source_export_name,
                    candidate.shape_id_global,
                    candidate.method.func_id,
                    candidate.method.target,
                    candidate.method.field_index,
                )
            })
            .collect::<Vec<_>>()
            .join("|");
        h.field("object_literal_method_candidates", &value);
    }

    // Imported param counts (HashMap — MUST sort).
    {
        let mut v: Vec<(&String, &usize)> = opts.imported_func_param_counts.iter().collect();
        v.sort_by(|a, b| a.0.cmp(b.0));
        let s = v
            .iter()
            .map(|(k, vv)| format!("{}={}", k, vv))
            .collect::<Vec<_>>()
            .join(",");
        h.field("imported_param_counts", &s);
    }
    // Imported rest-shape metadata (HashSet — MUST sort). These sets change
    // the cross-module call ABI even when the caller's HIR is unchanged.
    {
        let mut v: Vec<&String> = opts.imported_func_has_rest.iter().collect();
        v.sort();
        h.field(
            "imported_has_rest",
            &v.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(","),
        );
    }
    {
        let mut v: Vec<&String> = opts.imported_func_synthetic_arguments.iter().collect();
        v.sort();
        h.field(
            "imported_synthetic_arguments",
            &v.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(","),
        );
    }
    {
        let mut v: Vec<&String> = opts.imported_func_rest_and_arguments.iter().collect();
        v.sort();
        h.field(
            "imported_rest_and_arguments",
            &v.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(","),
        );
    }
    {
        let mut v: Vec<_> = opts.imported_func_receivers.iter().collect();
        v.sort_by_key(|(name, _)| *name);
        let s = v
            .iter()
            .map(|(name, receiver)| format!("{name}={receiver:?}"))
            .collect::<Vec<_>>()
            .join(",");
        h.field("imported_receivers", &s);
    }

    // Imported return types (HashMap — MUST sort). Type can contain nested
    // HashMaps (ObjectType::properties), so never use Debug output here.
    {
        let mut v: Vec<(&String, &perry_hir::types::Type)> =
            opts.imported_func_return_types.iter().collect();
        v.sort_by(|a, b| a.0.cmp(b.0));
        let s = v
            .iter()
            .map(|(k, vv)| format!("{}={}", k, stable_type_key(vv)))
            .collect::<Vec<_>>()
            .join(",");
        h.field("imported_return_types", &s);
    }

    // Imported vars (HashSet — MUST sort).
    {
        let mut v: Vec<&String> = opts.imported_vars.iter().collect();
        v.sort();
        h.field(
            "imported_vars",
            &v.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(","),
        );
    }

    // i18n snapshot — tuple of ordered Vecs + counts, no map involved.
    // Only the entry module embeds this, but hash it unconditionally so
    // a mis-flagged non-entry module can't collide with an entry one.
    if let Some(arc) = &opts.i18n_table {
        // Tier 4.6: deref the Arc<Tuple> to read the inner fields.
        let (translations, key_count, locale_count, locale_codes, default_idx, currencies) =
            arc.as_ref();
        h.field("i18n_kc", &key_count.to_string());
        h.field("i18n_lc", &locale_count.to_string());
        h.field("i18n_def", &default_idx.to_string());
        h.field("i18n_locales", &locale_codes.join(","));
        // Translations are a single long Vec — join with a NUL to avoid
        // substring ambiguity across entries.
        h.field("i18n_tr", &translations.join("\0"));
        // `[i18n.currencies]` is baked into the entry `main` prelude —
        // a change must invalidate the cached entry object. Pre-sorted
        // at snapshot construction, so the key is deterministic.
        let currencies_s = currencies
            .iter()
            .map(|(l, c)| format!("{}={}", l, c))
            .collect::<Vec<_>>()
            .join(",");
        h.field("i18n_currencies", &currencies_s);
    } else {
        h.field("i18n", "none");
    }

    // Dynamic import metadata is computed from the whole module graph, not
    // only this module's HIR. It directly controls emitted namespace globals,
    // namespace population, and dynamic-import dispatch.
    {
        let mut buf = String::new();
        for entry in &opts.namespace_entries {
            buf.push_str(&entry.name);
            buf.push('=');
            serialize_namespace_entry_kind(&entry.kind, &mut buf);
            buf.push('|');
        }
        h.field("namespace_entries", &buf);
    }
    {
        let mut v: Vec<(&String, &String)> = opts.dynamic_import_path_to_prefix.iter().collect();
        v.sort_by(|a, b| a.0.cmp(b.0));
        let s: String = v
            .iter()
            .map(|(path, prefix)| format!("{}={}", path, prefix))
            .collect::<Vec<_>>()
            .join(",");
        h.field("dynamic_import_path_to_prefix", &s);
    }

    h.field("nanbox_canon_contract", "required-handle-tag-v1");
    h.finish()
}

fn serialize_namespace_entry_kind(kind: &perry_codegen::NamespaceEntryKind, out: &mut String) {
    match kind {
        perry_codegen::NamespaceEntryKind::LocalVar { global_name } => {
            out.push_str("local_var:");
            out.push_str(global_name);
        }
        perry_codegen::NamespaceEntryKind::LocalFunction { wrap_symbol } => {
            out.push_str("local_fn:");
            out.push_str(wrap_symbol);
        }
        perry_codegen::NamespaceEntryKind::LocalClass { class_id } => {
            out.push_str("local_class:");
            out.push_str(&class_id.to_string());
        }
        perry_codegen::NamespaceEntryKind::LiveClass { class_id } => {
            out.push_str("live_class:");
            out.push_str(&class_id.to_string());
        }
        perry_codegen::NamespaceEntryKind::ForeignVar {
            source_prefix,
            source_local,
        } => {
            out.push_str("foreign_var:");
            out.push_str(source_prefix);
            out.push(':');
            out.push_str(source_local);
        }
        perry_codegen::NamespaceEntryKind::ForeignFunction {
            source_prefix,
            source_local,
            param_count,
        } => {
            out.push_str("foreign_fn:");
            out.push_str(source_prefix);
            out.push(':');
            out.push_str(source_local);
            out.push(':');
            out.push_str(&param_count.to_string());
        }
        perry_codegen::NamespaceEntryKind::NestedNamespace { source_prefix } => {
            out.push_str("nested_ns:");
            out.push_str(source_prefix);
        }
        perry_codegen::NamespaceEntryKind::DeferredNamespace { source_prefix } => {
            out.push_str("deferred_ns:");
            out.push_str(source_prefix);
        }
        perry_codegen::NamespaceEntryKind::NativeNamespace { specifier } => {
            out.push_str("native_ns:");
            out.push_str(specifier);
        }
    }
}
/// On-disk per-module object cache at `<cache_dir>/objects/<target>/<hash:016x>.o`,
/// where `cache_dir` defaults to `<project_root>/node_modules/.cache/perry`.
///
/// Each rayon codegen worker calls `lookup_path(key)`; on hit, it skips the
/// LLVM pipeline and links the cached object file directly. Older callers may
/// still call `lookup(key)` to materialize cached bytes. On miss, the worker
/// runs `compile_module` as usual and then calls `store_and_get_path(key,
/// bytes)` to populate the cache and link from the same stable cache path
/// future hits will use. Atomic (tmp + rename) writes and silent IO-error
/// handling mean the cache is strictly an optimization — any missing or
/// unreadable entry degrades gracefully to the uncached codepath.
///
/// Shared across rayon workers via `&self` — no locking is needed because
/// each key corresponds to a distinct file (the key includes this module's
/// source hash). Atomic counters track hit/miss/store for verbose reporting.
pub struct ObjectCache {
    /// Where to read/write cached objects. `None` when the cache is
    /// disabled (via `--no-cache`, or a non-writable
    /// project root).
    cache_dir: Option<PathBuf>,
    hits: AtomicUsize,
    misses: AtomicUsize,
    stores: AtomicUsize,
    store_errors: AtomicUsize,
    path_reuses: AtomicUsize,
    bytes_materialized: AtomicUsize,
}

impl ObjectCache {
    /// Create a new cache rooted at `<cache_dir>/objects/<target>/`, where
    /// `cache_dir` is the already-resolved Perry cache directory (see
    /// [`resolve_cache_dir`] — default `<project_root>/node_modules/.cache/perry`).
    /// `target_triple` is the LLVM target triple (or `"host"` for the host
    /// default). Passing `enabled = false` returns a no-op instance —
    /// every `lookup` misses and every `store` is a silent drop.
    pub fn new(cache_dir: &Path, target_triple: &str, enabled: bool) -> Self {
        let cache_dir = if enabled {
            let dir = cache_dir.join("objects").join(target_triple);
            match fs::create_dir_all(&dir) {
                Ok(()) => Some(dir),
                Err(_) => None, // silent degrade: cache stays disabled
            }
        } else {
            None
        };
        Self {
            cache_dir,
            hits: AtomicUsize::new(0),
            misses: AtomicUsize::new(0),
            stores: AtomicUsize::new(0),
            store_errors: AtomicUsize::new(0),
            path_reuses: AtomicUsize::new(0),
            bytes_materialized: AtomicUsize::new(0),
        }
    }

    /// Returns the cache file path for a given key, or `None` if the
    /// cache is disabled.
    fn path_for(&self, key: u64) -> Option<PathBuf> {
        self.cache_dir
            .as_ref()
            .map(|d| d.join(format!("{:016x}.o", key)))
    }

    /// Path of the FFI manifest that accompanies `<key>.o` (#6439).
    ///
    /// The manifest lists the `ext_registry` symbols this module's codegen
    /// emitted — one per line, sorted, possibly empty (the common case:
    /// most modules call no registered FFI at all). It exists because a
    /// cache hit skips codegen, and codegen is what tells the driver which
    /// external provider crates the link line needs. Without it the same
    /// sources link cold and fail warm.
    fn ffi_manifest_path_for(&self, key: u64) -> Option<PathBuf> {
        self.cache_dir
            .as_ref()
            .map(|d| d.join(format!("{:016x}.ffi", key)))
    }

    /// Path of the static shape seed sidecar that accompanies `<key>.o`
    /// (design step 4): the seedable static ShapeIds this module's guards
    /// embedded, one `perry_codegen::encode_static_seed` line each, possibly
    /// empty. Like the FFI manifest it exists because a hit skips codegen,
    /// and codegen is what reports them: without it a warm build would link
    /// a smaller seed set than a cold one.
    fn static_seeds_path_for(&self, key: u64) -> Option<PathBuf> {
        self.cache_dir
            .as_ref()
            .map(|d| d.join(format!("{:016x}.seeds", key)))
    }

    /// Look up a cached object by key. Returns `Some(bytes)` on hit,
    /// `None` on miss (cache disabled, file missing, or IO error).
    #[cfg(test)]
    pub fn lookup(&self, key: u64) -> Option<Vec<u8>> {
        let path = self.path_for(key)?;
        match fs::read(&path) {
            Ok(bytes) => {
                self.hits.fetch_add(1, Ordering::Relaxed);
                self.bytes_materialized
                    .fetch_add(bytes.len(), Ordering::Relaxed);
                Some(bytes)
            }
            Err(_) => {
                self.misses.fetch_add(1, Ordering::Relaxed);
                None
            }
        }
    }

    /// Look up a cached object by key and return its on-disk path without
    /// reading the object bytes into memory. We still open the file once so
    /// unreadable cache entries fall back to a fresh compile just like
    /// `lookup` would.
    #[cfg(test)] // production uses lookup_path_with_ffi
    pub fn lookup_path(&self, key: u64) -> Option<PathBuf> {
        let path = self.path_for(key)?;
        match fs::File::open(&path).and_then(|f| f.metadata()) {
            Ok(meta) if meta.is_file() => {
                self.hits.fetch_add(1, Ordering::Relaxed);
                self.path_reuses.fetch_add(1, Ordering::Relaxed);
                Some(path)
            }
            _ => {
                self.misses.fetch_add(1, Ordering::Relaxed);
                None
            }
        }
    }

    /// Cache-hit path for the codegen workers (#6439): returns the cached
    /// object, the FFI manifest recorded when it was compiled, and its static
    /// shape seed lines (design step 4). An entry missing either sidecar is a
    /// miss, for the same reason.
    ///
    /// An entry is only a hit when both halves are present. A `.o` without
    /// a manifest has unknowable FFI provenance, and guessing "no providers" would make
    /// the module link cold and fail warm. Reporting a miss
    /// recompiles the module once, writes the manifest, and the entry is
    /// whole from then on; no user action, no cache wipe.
    ///
    /// Counts a hit only when the entry is usable, so `--verbose` cache
    /// stats stay honest about what was actually reused.
    ///
    /// The seed lines are decoded here: an entry whose sidecar does not
    /// decode is unreadable, and an unreadable entry is a miss like a missing
    /// one (the module recompiles and the entry is rewritten), never an error.
    pub fn lookup_path_with_ffi(&self, key: u64) -> Option<reads::CachedObject> {
        let path = self.path_for(key)?;
        let manifest_path = self.ffi_manifest_path_for(key)?;
        let seeds_path = self.static_seeds_path_for(key)?;
        let object_ok = matches!(
            fs::File::open(&path).and_then(|f| f.metadata()),
            Ok(meta) if meta.is_file()
        );
        let lines = |text: String| -> Vec<String> {
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect()
        };
        let sidecars = object_ok
            .then(|| {
                let manifest = lines(fs::read_to_string(&manifest_path).ok()?);
                let seeds = lines(fs::read_to_string(&seeds_path).ok()?)
                    .iter()
                    .map(|line| perry_codegen::decode_static_seed(line))
                    .collect::<Option<Vec<_>>>()?;
                Some((manifest, seeds))
            })
            .flatten();
        match sidecars {
            Some((manifest, seeds)) => {
                self.hits.fetch_add(1, Ordering::Relaxed);
                self.path_reuses.fetch_add(1, Ordering::Relaxed);
                Some((path, manifest, seeds))
            }
            None => {
                self.misses.fetch_add(1, Ordering::Relaxed);
                None
            }
        }
    }

    /// Persist the FFI manifest for `key` (#6439). Atomic via tmp + rename,
    /// mirroring [`Self::store_and_get_path`], so a concurrent reader never
    /// sees a half-written manifest and pairs it with a complete `.o`.
    ///
    /// Best-effort: on IO failure the manifest is simply absent, which
    /// [`Self::lookup_path_with_ffi`] treats as a miss — the build stays
    /// correct and merely recompiles that module next time.
    pub fn store_ffi_manifest(&self, key: u64, symbols: &[&str]) {
        if let Some(path) = self.ffi_manifest_path_for(key) {
            Self::store_sidecar(&path, symbols);
        }
    }

    /// Persist the static shape seeds for `key` (design step 4), like
    /// [`Self::store_ffi_manifest`]; store it before the `.o`.
    ///
    /// The sidecar holds only what a warm build can replay exactly: every
    /// seed must decode back to itself. When one does not, nothing is
    /// written, any older sidecar is removed so the entry reads as a miss,
    /// and `false` tells the caller not to store the `.o` either.
    pub fn store_static_seeds(&self, key: u64, seeds: &[(u32, perry_codegen::BirthShape)]) -> bool {
        let Some(path) = self.static_seeds_path_for(key) else {
            return false;
        };
        let lines: Option<Vec<String>> = seeds
            .iter()
            .map(|(id, shape)| {
                let line = perry_codegen::encode_static_seed(*id, shape);
                let exact = perry_codegen::decode_static_seed(&line)
                    .is_some_and(|(back_id, back)| back_id == *id && &back == shape);
                exact.then_some(line)
            })
            .collect();
        match lines {
            Some(lines) => {
                Self::store_sidecar(&path, &lines.iter().map(String::as_str).collect::<Vec<_>>());
                true
            }
            None => {
                let _ = fs::remove_file(&path);
                self.store_errors.fetch_add(1, Ordering::Relaxed);
                false
            }
        }
    }

    /// Write one line-per-entry sidecar atomically (tmp + rename).
    fn store_sidecar(path: &std::path::Path, lines: &[&str]) {
        let mut body = lines.join("\n");
        if !body.is_empty() {
            body.push('\n');
        }
        let tmp_suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("sidecar");
        let tmp_path = path.with_extension(format!("{ext}.tmp.{:x}", tmp_suffix));
        if fs::write(&tmp_path, body)
            .and_then(|_| fs::rename(&tmp_path, path))
            .is_err()
        {
            let _ = fs::remove_file(&tmp_path);
        }
    }

    /// Store the freshly-compiled bytes under `key` and return the final
    /// cache path on success. Atomic via tmp + rename so a concurrent reader
    /// in another process never sees a partial file. IO errors are counted
    /// but not reported — the cache is strictly an optimization.
    pub fn store_and_get_path(&self, key: u64, bytes: &[u8]) -> Option<PathBuf> {
        let path = self.path_for(key)?;
        if perry_codegen::debug_units::names_retained_unit(bytes) {
            return None;
        }

        // Write to a unique tmp path in the same directory, then rename.
        // The tmp name mixes the key with a nanosecond timestamp so two
        // workers racing on the same key don't clobber each other's tmp
        // file mid-write (only the rename is atomic).
        let tmp_suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_path = path.with_extension(format!("o.tmp.{:x}", tmp_suffix));
        let result = fs::write(&tmp_path, bytes).and_then(|_| fs::rename(&tmp_path, &path));
        match result {
            Ok(()) => {
                self.stores.fetch_add(1, Ordering::Relaxed);
                Some(path)
            }
            Err(_) => {
                // Best-effort cleanup of the tmp file.
                let _ = fs::remove_file(&tmp_path);
                self.store_errors.fetch_add(1, Ordering::Relaxed);
                None
            }
        }
    }

    /// Store the freshly-compiled bytes under `key`. This compatibility
    /// wrapper keeps older tests/callers from depending on the returned path.
    #[cfg(test)]
    pub fn store(&self, key: u64, bytes: &[u8]) {
        let _ = self.store_and_get_path(key, bytes);
    }

    /// Whether the cache is actually writing to disk. `false` when
    /// disabled by `--no-cache`, or by a
    /// create-dir failure.
    pub fn is_enabled(&self) -> bool {
        self.cache_dir.is_some()
    }

    pub fn hits(&self) -> usize {
        self.hits.load(Ordering::Relaxed)
    }

    pub fn misses(&self) -> usize {
        self.misses.load(Ordering::Relaxed)
    }

    pub fn stores(&self) -> usize {
        self.stores.load(Ordering::Relaxed)
    }

    pub fn store_errors(&self) -> usize {
        self.store_errors.load(Ordering::Relaxed)
    }

    pub fn path_reuses(&self) -> usize {
        self.path_reuses.load(Ordering::Relaxed)
    }

    pub fn bytes_materialized(&self) -> usize {
        self.bytes_materialized.load(Ordering::Relaxed)
    }
}
#[cfg(test)]
mod object_cache_tests;
mod reads;
pub(crate) use reads::KeptEntries;
pub use reads::{ToldEntry, check_key_slice};
