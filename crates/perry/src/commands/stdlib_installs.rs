//! Which perry-stdlib feature installs a program links.
//!
//! perry-stdlib's always-live hubs reach optional subsystems only through hook
//! slots that each feature fills from its own `js_stdlib_install_*` entry point
//! (perry-stdlib `common::feature_hooks`). Whenever the stdlib is linked, the
//! link step generates an object (perry-codegen
//! `stubs::generate_feature_installer_object`) whose static constructor
//! registers an installer calling the entry points chosen here;
//! `js_stdlib_init_dispatch` runs it.
//!
//! - an auto-optimized archive was built with exactly the program's features,
//!   so the installer calls `js_stdlib_install_compiled` and installs all of
//!   them — the behavior every link had before the hooks existed;
//! - a prebuilt full-feature archive (an installed perry with no workspace to
//!   rebuild from) installs only the features the program needs, so the linker
//!   can drop the rest of the archive. [`install_symbols`] maps that feature
//!   set to entry points.

use std::collections::BTreeSet;

/// Installs every feature the linked archive was compiled with.
pub const INSTALL_COMPILED_SYMBOL: &str = "js_stdlib_install_compiled";

/// What the generated installer should do.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum FeatureInstalls {
    /// Install every compiled feature (auto-optimized or opted-out links, and
    /// programs whose dynamic code the compiler cannot see through).
    #[default]
    Compiled,
    /// Install exactly these perry-stdlib Cargo features (prebuilt link).
    Selected(BTreeSet<String>),
}

/// Each installable feature's entry point and the perry-stdlib Cargo features
/// whose `[features]` closure contains it. A program selecting any trigger gets
/// the install; the `triggers_match_cargo_feature_closure` test keeps this in
/// step with `crates/perry-stdlib/Cargo.toml`, so a new implication there
/// fails the test instead of silently leaving a subsystem uninstalled.
const INSTALLS: &[(&str, &[&str])] = &[
    (
        "js_stdlib_install_bundled_streams",
        &[
            "bundled-streams",
            "default",
            "full",
            "http-client",
            "streams-brotli",
            "streams-compression",
            "web-fetch",
        ],
    ),
    (
        "js_stdlib_install_streams_compression",
        &["default", "full", "streams-brotli", "streams-compression"],
    ),
    (
        "js_stdlib_install_events",
        &["bundled-events", "default", "full"],
    ),
    (
        "js_stdlib_install_database_sqlite",
        &[
            "database",
            "database-sqlite",
            "default",
            "full",
            "sqlite-owner-bench",
        ],
    ),
    ("js_stdlib_install_crypto", &["crypto", "default", "full"]),
    (
        "js_stdlib_install_tls_runtime",
        &["default", "external-net-tls", "full", "tls", "tls-runtime"],
    ),
    (
        "js_stdlib_install_compression_gzip",
        &[
            "compression",
            "compression-brotli",
            "compression-gzip",
            "compression-zstd",
            "default",
            "full",
        ],
    ),
    (
        "js_stdlib_install_external_zlib_pump",
        &["default", "external-zlib-pump", "full"],
    ),
    (
        "js_stdlib_install_external_http_client_pump",
        &["default", "external-http-client-pump", "full"],
    ),
    (
        "js_stdlib_install_external_http_server_pump",
        &["default", "external-http-server-pump", "full"],
    ),
    (
        "js_stdlib_install_external_net_pump",
        &["default", "external-net-pump", "full"],
    ),
    (
        "js_stdlib_install_external_net_tls",
        &["default", "external-net-tls", "full"],
    ),
    (
        "js_stdlib_install_external_tls_server",
        &["default", "external-tls-server", "full"],
    ),
    (
        "js_stdlib_install_web_fetch",
        &["default", "full", "http-client", "web-fetch"],
    ),
    (
        "js_stdlib_install_turnloop_http_client",
        &[
            "default",
            "full",
            "http-client",
            "turnloop-http-client",
            "web-fetch",
        ],
    ),
];

/// The install entry points a program with stdlib features `features` needs,
/// in table order.
pub fn install_symbols(features: &BTreeSet<String>) -> Vec<String> {
    INSTALLS
        .iter()
        .filter(|(_, triggers)| triggers.iter().any(|t| features.contains(*t)))
        .map(|(symbol, _)| (*symbol).to_string())
        .collect()
}

/// The external adapters the WASI bundle links
/// (`perry-runtime-static`'s `wasi-node-modules`). They are installer-only:
/// no import selects them, and `js_stdlib_install_compiled` omits them, so a
/// program that imports `node:http` or `node:zlib` would otherwise find no
/// dispatch for the bundled wrapper crates. A test keeps this list equal to
/// the `external-*` features that Cargo feature forwards.
#[cfg(any(test, feature = "target-wasi"))]
const WASI_ADAPTERS: &[&str] = &[
    "external-http-client-pump",
    "external-http-server-pump",
    "external-net-pump",
    "external-net-tls",
    "external-tls-server",
    "external-ws-pump",
    "external-zlib-pump",
];

/// The stdlib installs of a WASI program (wasm32-wasip2 or wasm32-wasip1): the features its imports
/// select, plus [`WASI_ADAPTERS`].
///
/// The bundle serves zlib through perry-ext-zlib and `external-zlib-pump`, as a
/// routed native link does, so the `compression*` features an import selects
/// are not installed: the bundle does not compile perry-stdlib's copy. Nor
/// does it compile SQLite (`database*`): a program whose dependencies only
/// reach `node:sqlite` on a path it never takes (undici's SQLite cache store)
/// still links. SQLite itself stays unsupported on wasip1.
#[cfg(any(test, feature = "target-wasi"))]
pub fn wasi_stdlib_installs(program_features: &BTreeSet<String>) -> FeatureInstalls {
    FeatureInstalls::Selected(
        program_features
            .iter()
            .filter(|feature| {
                !feature.starts_with("compression") && !feature.starts_with("database")
            })
            .cloned()
            .chain(WASI_ADAPTERS.iter().map(|f| f.to_string()))
            .collect(),
    )
}

/// The install entry points the generated installer calls for `installs`.
pub fn installer_callees(installs: &FeatureInstalls) -> Vec<String> {
    match installs {
        FeatureInstalls::Compiled => vec![INSTALL_COMPILED_SYMBOL.to_string()],
        FeatureInstalls::Selected(features) => install_symbols(features),
    }
}

/// `readline.Interface` constructs through a slot that perry-stdlib fills. A
/// program that does not import the module leaves it out.
pub(crate) fn install_readline(callees: &mut Vec<String>) {
    callees.push("js_stdlib_install_readline".into());
}

/// The crypto install: the name routers of `node:crypto` and WebCrypto and
/// the handle arms of the crypto family.
pub const CRYPTO_INSTALL_SYMBOL: &str = "js_stdlib_install_crypto";

/// [`installer_callees`] by member: a selected install whose surface the
/// program reaches only through members it calls by name is left out, so the
/// linker drops its dispatch.
///
/// - crypto: every crypto value the runtime dispatches through the install is
///   born in perry-stdlib, and its birth installs it
///   (perry-stdlib `crypto::install_at_birth`). The installer names it only
///   when the program may resolve a crypto member by name at run time
///   (`crypto_names_open`: the compiled objects arm the `node:crypto`
///   namespace, the program reads the global `crypto`, or it can resolve a
///   builtin by a run-time name; `link_stage/runtime_installs.rs`).
pub fn member_installer_callees(
    installs: &FeatureInstalls,
    crypto_names_open: bool,
) -> Vec<String> {
    let mut callees = installer_callees(installs);
    if !crypto_names_open {
        callees.retain(|symbol| symbol != CRYPTO_INSTALL_SYMBOL);
    }
    callees
}

/// Installs every runtime feature the linked `libperry_runtime.a` was
/// compiled with.
pub const RUNTIME_INSTALL_COMPILED_SYMBOL: &str = "js_runtime_install_compiled";

/// perry-runtime's installable features, as [`INSTALLS`] is for perry-stdlib:
/// each entry point and the perry-runtime Cargo features whose `[features]`
/// closure contains it (checked against `crates/perry-runtime/Cargo.toml` by
/// `runtime_triggers_match_cargo_feature_closure`). The runtime's always-live
/// hubs reach these features only through slots the installs fill
/// (perry-runtime `feature_hooks`).
pub(crate) const RUNTIME_INSTALLS: &[(&str, &[&str])] = &[
    ("js_runtime_install_dyn_eval", &["default", "dyn-eval"]),
    // Heap snapshots and `process.report`: user APIs, always compiled, reached
    // only through the slots this install fills.
    (
        "js_runtime_install_diagnostics",
        &["default", "diagnostics"],
    ),
    (
        "js_runtime_install_bun_cli_utils",
        &["bun-cli-utils", "default"],
    ),
    (
        "js_runtime_install_intl_namespace",
        &["default", "intl-full-data", "intl-namespace"],
    ),
    ("js_runtime_install_temporal", &["default", "temporal"]),
    (
        "js_runtime_install_intl_datetime",
        &["default", "intl-datetime", "intl-full-data"],
    ),
    (
        "js_runtime_install_intl_display_names",
        &["default", "intl-display-names", "intl-full-data"],
    ),
    (
        "js_runtime_install_regex_engine",
        &["default", "regex-engine"],
    ),
    ("js_runtime_install_regex_unicode", &["regex-unicode"]),
    ("js_runtime_install_url_engine", &["default", "url-engine"]),
    // Always compiled (no Cargo feature): perry names these installs for a
    // program with an approved native addon / that uses WebAssembly, or that
    // uses the hook-gated Unicode tables, `globalThis` member tables and Node
    // modules named in `optimized_libs::auto_optimized_cross_features`.
    ("js_runtime_install_string_normalize", &["string-normalize"]),
    (
        "js_runtime_install_intl_collation",
        &["default", "intl-collation"],
    ),
    ("js_runtime_install_intl_segmenter", &["intl-segmenter"]),
    ("js_runtime_install_intl_locale", &["intl-locale"]),
    ("js_runtime_install_global_math", &["global-math"]),
    ("js_runtime_install_global_json", &["global-json"]),
    ("js_runtime_install_json_format", &["json-format"]),
    ("js_runtime_install_json_engine", &["json-engine"]),
    ("js_runtime_install_turnloop", &["turnloop"]),
    ("js_runtime_install_bigint", &["bigint"]),
    ("js_runtime_install_proxy", &["proxy"]),
    ("js_runtime_install_async_hooks", &["async-hooks"]),
    ("js_runtime_install_thread", &["thread"]),
    ("js_runtime_install_date", &["date"]),
    ("js_runtime_install_perf_hooks", &["perf-hooks"]),
    ("js_runtime_install_os", &["os"]),
    ("js_runtime_install_process_stdio", &["process-stdio"]),
    ("js_runtime_install_messaging", &["messaging"]),
    ("js_runtime_install_event_target", &["event-target"]),
    ("js_runtime_install_navigator", &["navigator"]),
    ("js_runtime_install_typedarray", &["typedarray"]),
    ("js_runtime_install_byte_dispatch", &["byte-dispatch"]),
    ("js_runtime_install_promise_api", &["promise-api"]),
    ("js_runtime_install_iterator_helpers", &["iterator-helpers"]),
    ("js_runtime_install_string_dispatch", &["string-dispatch"]),
    (
        "js_runtime_install_collection_dispatch",
        &["collection-dispatch"],
    ),
    ("js_runtime_install_object_statics", &["object-statics"]),
    ("js_runtime_install_object_values", &["object-values"]),
    ("js_runtime_install_native_globals", &["native-globals"]),
    ("js_runtime_install_global_reflect", &["global-reflect"]),
    ("js_runtime_install_global_atomics", &["global-atomics"]),
    ("js_runtime_install_global_url", &["global-url"]),
    ("js_runtime_install_global_text", &["global-text"]),
    ("js_runtime_install_global_websocket", &["global-websocket"]),
    ("js_runtime_install_global_webcrypto", &["global-webcrypto"]),
    ("js_runtime_install_global_webfetch", &["global-webfetch"]),
    ("js_runtime_install_proc_ipc", &["proc-ipc"]),
    ("js_runtime_install_mod_dgram", &["mod-dgram"]),
    (
        "js_runtime_install_mod_http2_constants",
        &["mod-http2-constants"],
    ),
    ("js_runtime_install_mod_node_test", &["mod-node-test"]),
    ("js_runtime_install_node_api_host", &["node-api-host"]),
    ("js_runtime_install_wasm_host", &["wasm-host"]),
];

/// The `void()` registration perry-wasm-host exports: the generated
/// constructor calls it so the host's entry points reach the runtime
/// (`perry_abi::wasm_host`) before `js_runtime_install_wasm_host` runs.
pub const WASM_HOST_REGISTER_SYMBOL: &str = "perry_wasm_host_register";

/// The runtime install entry points the generated installer calls for
/// `installs` (perry-runtime features, without the `perry-runtime/` prefix).
pub fn runtime_installer_callees(installs: &FeatureInstalls) -> Vec<String> {
    match installs {
        FeatureInstalls::Compiled => vec![RUNTIME_INSTALL_COMPILED_SYMBOL.to_string()],
        FeatureInstalls::Selected(features) => RUNTIME_INSTALLS
            .iter()
            .filter(|(_, triggers)| triggers.iter().any(|t| features.contains(*t)))
            .map(|(symbol, _)| installer_symbol(symbol))
            .collect(),
    }
}

/// The diagnostics install as [`RUNTIME_INSTALLS`] names it.
const DIAGNOSTICS_INSTALL_SYMBOL: &str = "js_runtime_install_diagnostics";

/// The entry point the installer calls for a [`RUNTIME_INSTALLS`] symbol: the
/// symbol itself, except that a compile with a GC collector diagnostics knob
/// on (`gc_collector_diagnostics_requested`) calls the diagnostics install
/// that also selects the diagnostic collector body from the first collection
/// (perry-runtime `js_runtime_install_gc_diagnostics`). The plain install
/// selects it at the program's first heap snapshot or `process.report`.
fn installer_symbol(symbol: &str) -> String {
    installer_symbol_for(
        symbol,
        crate::commands::compile::gc_collector_diagnostics_requested(),
    )
    .to_string()
}

/// [`installer_symbol`] for a known knob state: the one place that names the
/// diagnostics install's variant.
fn installer_symbol_for(symbol: &str, gc_collector_diagnostics: bool) -> &str {
    if symbol == DIAGNOSTICS_INSTALL_SYMBOL && gc_collector_diagnostics {
        "js_runtime_install_gc_diagnostics"
    } else {
        symbol
    }
}

/// The runtime families whose install the whole-program fact `family_reach`
/// decides instead of the detector (DESIGN-family-reach, PR 3): the byte
/// cells (typed arrays, Buffer, ArrayBuffer) with their methods by name, and
/// Temporal (R-TOP-HOLDS: its L1 verdict is what an unknown value may hold).
/// Every other family's install is still the detector's answer.
pub const FACT_LINKED_FAMILIES: &[&str] = &["typedarray", "byte_dispatch", "temporal"];

/// How the link decision of a fact-linked family reads `family_reach`
/// (`PERRY_FACTS_FAMILY_LINK`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FamilyLink {
    /// `0` / `off` / `false`: the detector decides, no claim.
    Off,
    /// The default: the fact only REMOVES. A family the detector selected
    /// and the fact says is never created or observed is left out of the
    /// link and claimed; everything else is the detector's answer. A binary
    /// is the one the detector alone builds, or a smaller one.
    Shrink,
    /// `full`: the install follows the fact both ways. A family the fact
    /// says may be used is linked although the detector saw no name (a
    /// constructor reached through a constant computed key), and every
    /// `never` is claimed. Costs the group in every program whose fact is
    /// live only because a value is unknown.
    Full,
}

pub fn family_link() -> FamilyLink {
    match std::env::var("PERRY_FACTS_FAMILY_LINK").as_deref() {
        Ok("0") | Ok("off") | Ok("false") => FamilyLink::Off,
        Ok("full") => FamilyLink::Full,
        _ => FamilyLink::Shrink,
    }
}

/// The families `family_reach` says may be created or observed: the link
/// decision of the fact-linked runtime families. `None`: no fact (the facts
/// are off, a per-unit run, the switch is off), the detector decides.
///
/// In a program with code the solve does not read that can name builtin
/// members (`compile::unseen_code_names_builtins`), the groups such
/// code can need (`UNSEEN_CODE_FAMILIES`) are live whatever the fact says.
pub fn family_live(
    facts: Option<&perry_wpfacts::ProgramFacts>,
    ctx: &crate::commands::compile::CompilationContext,
) -> Option<perry_runtime_manifest::families::FamilySet> {
    use crate::commands::compile::unseen_code_names_builtins;
    use perry_runtime_manifest::families::{UNSEEN_CODE_FAMILIES, all_families, family_bit};
    let kept = if unseen_code_names_builtins(ctx) {
        UNSEEN_CODE_FAMILIES
            .iter()
            .fold(0, |set, id| set | family_bit(id))
    } else {
        0
    };
    facts
        .filter(|_| family_link() != FamilyLink::Off)
        .and_then(|pf| pf.family_reach.as_ref())
        .map(|reach| (all_families() & !reach.never()) | kept)
}

/// The runtime install entry points of the generated installer, and the
/// image's family claim (a bit per family in table order; 0 = none).
///
/// `live` is the fact ([`family_live`]). For a family in
/// [`FACT_LINKED_FAMILIES`] with a prebuilt archive:
/// - never by the fact and selected by the detector: its install is not
///   named, so the linker drops the group, and the family is in the claim: a
///   value of it that is born anyway aborts at its birth (perry-runtime
///   `family_never`) instead of meeting an empty slot;
/// - otherwise the detector's answer and no claim ([`FamilyLink::Shrink`]);
///   with [`FamilyLink::Full`] a live family is linked whatever the detector
///   saw and every never is claimed.
///
/// In check mode with the instrumented runtime, whose witnesses report a
/// false `never` with verdict `family`, the detector decides and nothing is
/// claimed, so the program runs on to the witness.
pub fn runtime_installer_callees_by_fact(
    installs: &FeatureInstalls,
    live: Option<perry_runtime_manifest::families::FamilySet>,
) -> (Vec<String>, u64) {
    callees_by_fact(
        installs,
        live,
        perry_codegen::verify_facts::family_claims_on(),
        family_link(),
    )
}

fn callees_by_fact(
    installs: &FeatureInstalls,
    live: Option<perry_runtime_manifest::families::FamilySet>,
    witnessed: bool,
    mode: FamilyLink,
) -> (Vec<String>, u64) {
    use perry_runtime_manifest::families::{RUNTIME_FAMILIES, family_bit, install_symbol};
    let detector = runtime_installer_callees(installs);
    let (FeatureInstalls::Selected(_), Some(live), false) = (installs, live, witnessed) else {
        return (detector, 0);
    };
    if mode == FamilyLink::Off {
        return (detector, 0);
    }
    let mut never = 0;
    let mut callees = Vec::new();
    for (symbol, _) in RUNTIME_INSTALLS {
        let selected = detector.iter().any(|d| *d == installer_symbol(symbol));
        let family = RUNTIME_FAMILIES
            .iter()
            .find(|f| install_symbol(f) == *symbol && FACT_LINKED_FAMILIES.contains(&f.id));
        let wanted = match family {
            Some(f) if live & family_bit(f.id) != 0 => selected || mode == FamilyLink::Full,
            Some(f) => {
                if selected || mode == FamilyLink::Full {
                    never |= family_bit(f.id);
                }
                false
            }
            None => selected,
        };
        if wanted {
            callees.push(installer_symbol(symbol));
        }
    }
    (callees, never)
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::{BTreeMap, BTreeSet};

    /// The crypto install is named only when a crypto member can be resolved
    /// by name; the other selected installs stay.
    #[test]
    fn crypto_install_follows_the_names_fact() {
        let installs = selected(&["crypto", "web-fetch"]);
        let open = member_installer_callees(&installs, true);
        assert!(open.iter().any(|s| s == CRYPTO_INSTALL_SYMBOL));
        let closed = member_installer_callees(&installs, false);
        assert!(!closed.iter().any(|s| s == CRYPTO_INSTALL_SYMBOL));
        assert!(closed.iter().any(|s| s == "js_stdlib_install_web_fetch"));
        assert_eq!(
            member_installer_callees(&FeatureInstalls::Compiled, false),
            vec![INSTALL_COMPILED_SYMBOL.to_string()]
        );
    }

    fn selected(features: &[&str]) -> FeatureInstalls {
        FeatureInstalls::Selected(features.iter().map(|f| f.to_string()).collect())
    }

    /// The byte cells' installs are the detector's answer minus what the
    /// fact says is never used; a removed family is the image's claim.
    #[test]
    fn the_fact_removes_the_byte_cell_install() {
        use FamilyLink::{Full, Off, Shrink};
        use perry_runtime_manifest::families::{all_families, family_bit};
        let bytes = family_bit("typedarray") | family_bit("byte_dispatch");
        let typedarray = "js_runtime_install_typedarray".to_string();
        let dispatch = "js_runtime_install_byte_dispatch".to_string();
        let date = "js_runtime_install_date".to_string();
        // Temporal is fact-linked too (`full` links it when live): selected
        // and live in every case here, so it stays as the detector chose.
        let temporal = "js_runtime_install_temporal".to_string();
        let on = selected(&["typedarray", "byte-dispatch", "temporal", "date"]);
        let off = selected(&["temporal", "date"]);
        let never = Some(all_families() & !bytes);
        // Never by the fact: dropped although the detector selected it, and claimed.
        for mode in [Shrink, Full] {
            let (callees, claim) = callees_by_fact(&on, never, false, mode);
            assert_eq!(callees, vec![temporal.clone(), date.clone()]);
            assert_eq!(claim, bytes);
        }
        // A native build always selects the methods by name, also where the
        // detector saw no byte cell: what is left out is what is claimed.
        assert_eq!(
            callees_by_fact(
                &selected(&["byte-dispatch", "temporal", "date"]),
                never,
                false,
                Shrink
            ),
            (
                vec![temporal.clone(), date.clone()],
                family_bit("byte_dispatch")
            )
        );
        // Never, and the detector did not select it: the binary is the
        // detector's, with no claim; `full` claims.
        assert_eq!(
            callees_by_fact(&off, never, false, Shrink),
            (vec![temporal.clone(), date.clone()], 0)
        );
        assert_eq!(
            callees_by_fact(&off, never, false, Full),
            (vec![temporal.clone(), date.clone()], bytes)
        );
        // Live by the fact, missed by the detector: the detector's answer;
        // `full` links it. No claim.
        assert_eq!(
            callees_by_fact(&off, Some(bytes | family_bit("temporal")), false, Shrink),
            (vec![temporal.clone(), date.clone()], 0)
        );
        assert_eq!(
            callees_by_fact(&off, Some(bytes | family_bit("temporal")), false, Full),
            (
                vec![
                    temporal.clone(),
                    date.clone(),
                    typedarray.clone(),
                    dispatch.clone()
                ],
                0
            )
        );
        // No fact, the switch off, or check mode with the witnesses: the
        // detector, and no claim.
        for installs in [&on, &off] {
            let detector = (runtime_installer_callees(installs), 0);
            assert_eq!(callees_by_fact(installs, None, false, Shrink), detector);
            assert_eq!(callees_by_fact(installs, never, false, Off), detector);
            assert_eq!(callees_by_fact(installs, never, true, Shrink), detector);
            assert_eq!(callees_by_fact(installs, never, true, Full), detector);
        }
        // An archive compiled for the program installs what it was compiled with.
        assert_eq!(
            callees_by_fact(&FeatureInstalls::Compiled, Some(0), false, Full),
            (vec![RUNTIME_INSTALL_COMPILED_SYMBOL.to_string()], 0)
        );
        // The order is the table's, as the detector's list is.
        let both = selected(&["typedarray", "byte-dispatch", "temporal", "date", "os"]);
        for mode in [Shrink, Full] {
            assert_eq!(
                callees_by_fact(&both, Some(all_families()), false, mode).0,
                runtime_installer_callees(&both)
            );
        }
    }

    /// perry-stdlib's `[features]` table as `name -> [entries]`, parsed from
    /// the workspace copy. Only same-crate entries (no `dep:` / `x/y`) matter
    /// for the closure.
    fn stdlib_feature_table() -> Option<BTreeMap<String, Vec<String>>> {
        feature_table("perry-stdlib")
    }

    fn feature_table(krate: &str) -> Option<BTreeMap<String, Vec<String>>> {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../{krate}/Cargo.toml"));
        let text = std::fs::read_to_string(path).ok()?;
        let doc: toml::Table = text.parse().ok()?;
        let features = doc.get("features")?.as_table()?;
        Some(
            features
                .iter()
                .map(|(name, entries)| {
                    let entries = entries
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|e| e.as_str())
                                .filter(|e| !e.starts_with("dep:") && !e.contains('/'))
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    (name.clone(), entries)
                })
                .collect(),
        )
    }

    fn closure(table: &BTreeMap<String, Vec<String>>, root: &str) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![root.to_string()];
        while let Some(f) = stack.pop() {
            if seen.insert(f.clone()) {
                stack.extend(table.get(&f).cloned().unwrap_or_default());
            }
        }
        seen
    }

    /// The feature an install symbol is named after (`events` installs the
    /// `bundled-events` module helpers).
    fn installed_feature(symbol: &str) -> &str {
        match symbol {
            "js_stdlib_install_events" => "bundled-events",
            s => s.strip_prefix("js_stdlib_install_").unwrap(),
        }
    }

    #[test]
    fn triggers_match_cargo_feature_closure() {
        let Some(table) = stdlib_feature_table() else {
            // Packaged build without the workspace sibling: nothing to check.
            return;
        };
        for (symbol, triggers) in INSTALLS {
            let installed = installed_feature(symbol).replace('_', "-");
            let expected: BTreeSet<String> = table
                .keys()
                .filter(|f| closure(&table, f).contains(&installed))
                .cloned()
                .collect();
            let listed: BTreeSet<String> = triggers.iter().map(|t| t.to_string()).collect();
            assert_eq!(
                listed, expected,
                "{symbol}: trigger list must equal every perry-stdlib feature whose closure \
                 contains `{installed}` (update INSTALLS after changing Cargo.toml [features])"
            );
        }
    }

    #[test]
    fn every_install_symbol_is_defined_by_perry_stdlib() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../perry-stdlib/src/common/feature_hooks.rs");
        let Ok(source) = std::fs::read_to_string(path) else {
            return;
        };
        for (symbol, _) in INSTALLS {
            assert!(
                source.contains(&format!("pub extern \"C\" fn {symbol}()")),
                "{symbol} is listed here but perry-stdlib does not define it"
            );
        }
        for line in source.lines() {
            if let Some(rest) = line
                .trim()
                .strip_prefix("pub extern \"C\" fn js_stdlib_install_")
            {
                let symbol = format!("js_stdlib_install_{}", rest.split('(').next().unwrap());
                assert!(
                    symbol == INSTALL_COMPILED_SYMBOL || INSTALLS.iter().any(|(s, _)| *s == symbol),
                    "perry-stdlib defines {symbol} but INSTALLS does not list it"
                );
            }
        }
    }

    #[test]
    fn selected_features_map_to_their_installs() {
        let features: BTreeSet<String> = ["web-fetch", "external-net-pump", "async-runtime"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            install_symbols(&features),
            vec![
                "js_stdlib_install_bundled_streams",
                "js_stdlib_install_external_net_pump",
                "js_stdlib_install_web_fetch",
                "js_stdlib_install_turnloop_http_client",
            ]
        );
        assert_eq!(
            installer_callees(&FeatureInstalls::Compiled),
            vec![INSTALL_COMPILED_SYMBOL.to_string()]
        );
    }

    /// The perry-stdlib features `perry-runtime-static`'s `wasi-node-modules`
    /// forwards (`perry-stdlib/<feature>` entries), the single source of what
    /// the WASI bundle compiles.
    fn bundle_stdlib_features() -> Option<BTreeSet<String>> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../perry-runtime-static/Cargo.toml");
        let doc: toml::Table = std::fs::read_to_string(path).ok()?.parse().ok()?;
        Some(
            doc["features"]["wasi-node-modules"]
                .as_array()?
                .iter()
                .filter_map(|e| e.as_str()?.strip_prefix("perry-stdlib/"))
                .map(str::to_string)
                .collect(),
        )
    }

    #[test]
    fn wasi_adapters_are_the_bundles_external_features() {
        let Some(bundle) = bundle_stdlib_features() else {
            return;
        };
        let forwarded: BTreeSet<String> = bundle
            .into_iter()
            .filter(|f| f.starts_with("external-"))
            .collect();
        let listed: BTreeSet<String> = WASI_ADAPTERS.iter().map(|f| f.to_string()).collect();
        assert_eq!(
            listed, forwarded,
            "WASI_ADAPTERS must equal the external-* features wasi-node-modules forwards"
        );
    }

    #[test]
    fn wasi_program_installs_are_all_compiled_into_the_bundle() {
        let (Some(table), Some(bundle)) = (stdlib_feature_table(), bundle_stdlib_features()) else {
            return;
        };
        let compiled: BTreeSet<String> = bundle.iter().flat_map(|f| closure(&table, f)).collect();
        // Every module the WASI bundle is meant to serve, plus the other
        // imports with an install entry that a program may reach.
        let modules = [
            "http",
            "https",
            "http2",
            "net",
            "tls",
            "perry/websocket",
            "zlib",
            "events",
            "crypto",
            "streams",
            "stream/web",
            "fs/promises",
            "readline",
            "node:sqlite",
        ];
        for module in modules {
            let imports = BTreeSet::from([module.to_string()]);
            let features =
                crate::commands::stdlib_features::compute_required_features(&imports, true, true);
            let features: BTreeSet<String> = features.iter().map(|f| f.to_string()).collect();
            let FeatureInstalls::Selected(selected) = wasi_stdlib_installs(&features) else {
                panic!("WASI installs are always Selected");
            };
            for symbol in install_symbols(&selected) {
                let installed = installed_feature(&symbol).replace('_', "-");
                assert!(
                    compiled.contains(&installed),
                    "`{module}` selects {symbol}, but the WASI bundle does not compile \
                     perry-stdlib feature `{installed}`"
                );
            }
        }
    }

    #[test]
    fn wasi_installs_add_the_adapters_and_skip_the_compression_features() {
        let features: BTreeSet<String> = ["compression-gzip", "database-sqlite", "web-fetch"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let callees = installer_callees(&wasi_stdlib_installs(&features));
        assert!(
            callees
                .iter()
                .any(|i| i == "js_stdlib_install_external_zlib_pump")
        );
        assert!(callees.iter().any(|i| i == "js_stdlib_install_web_fetch"));
        assert!(
            !callees
                .iter()
                .any(|i| i == "js_stdlib_install_compression_gzip")
        );
        assert!(
            !callees
                .iter()
                .any(|i| i == "js_stdlib_install_database_sqlite")
        );
    }

    #[test]
    fn runtime_triggers_match_cargo_feature_closure() {
        let Some(table) = feature_table("perry-runtime") else {
            return;
        };
        for (symbol, triggers) in RUNTIME_INSTALLS {
            let installed = symbol
                .strip_prefix("js_runtime_install_")
                .unwrap()
                .replace('_', "-");
            let listed: BTreeSet<String> = triggers.iter().map(|t| t.to_string()).collect();
            if !table.contains_key(&installed) {
                // An always-compiled install: perry selects it by its own name.
                assert_eq!(
                    listed,
                    BTreeSet::from([installed.clone()]),
                    "{symbol}: an install with no Cargo feature is triggered by its name only"
                );
                continue;
            }
            let expected: BTreeSet<String> = table
                .keys()
                .filter(|f| closure(&table, f).contains(&installed))
                .cloned()
                .collect();
            assert_eq!(
                listed, expected,
                "{symbol}: trigger list must equal every perry-runtime feature whose closure \
                 contains `{installed}` (update RUNTIME_INSTALLS after changing Cargo.toml [features])"
            );
        }
    }

    /// The runtime families (`perry_runtime_manifest::families`, the list the
    /// `family_reach` fact is over) are exactly the runtime installs, in
    /// this table's order: one list of install groups.
    #[test]
    fn runtime_families_are_the_runtime_installs() {
        use perry_runtime_manifest::families::{RUNTIME_FAMILIES, install_symbol};
        let families: Vec<String> = RUNTIME_FAMILIES.iter().map(install_symbol).collect();
        let installs: Vec<String> = RUNTIME_INSTALLS
            .iter()
            .map(|(symbol, _)| symbol.to_string())
            .collect();
        assert_eq!(families, installs);
    }

    #[test]
    fn every_runtime_install_symbol_is_defined_by_perry_runtime() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../perry-runtime/src/feature_hooks.rs");
        let Ok(source) = std::fs::read_to_string(path) else {
            return;
        };
        for (symbol, _) in RUNTIME_INSTALLS {
            assert!(
                source.contains(&format!("pub extern \"C\" fn {symbol}()")),
                "{symbol} is listed here but perry-runtime does not define it"
            );
        }
        for line in source.lines() {
            if let Some(rest) = line
                .trim()
                .strip_prefix("pub extern \"C\" fn js_runtime_install_")
            {
                let symbol = format!("js_runtime_install_{}", rest.split('(').next().unwrap());
                // A listed install, or the variant the installer calls for
                // one of them (`installer_symbol_for`).
                assert!(
                    symbol == RUNTIME_INSTALL_COMPILED_SYMBOL
                        || RUNTIME_INSTALLS.iter().any(|(s, _)| {
                            *s == symbol || installer_symbol_for(s, true) == symbol
                        }),
                    "perry-runtime defines {symbol} but RUNTIME_INSTALLS does not list it"
                );
            }
        }
    }
}
