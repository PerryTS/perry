//! SYMGLOB1: the O3 key cycle (opentelemetry `global-utils.js`). A store into
//! the global object under a `Symbol.for(..)` key is the program's only
//! global store. Lowered as the compiler lowers with facts on (the
//! patched-builtins scan, namespace pairs), the key is the registry symbol
//! (ECMA-262 20.4.2.2), so the store writes only that symbol-keyed property
//! (10.1.9 OrdinarySet) and no String-named global binding: the global
//! `Symbol` read stays the builtin, `Symbol.for(..)` stays a symbol, and the
//! cycle key ⊤ -> any-key global store -> `Symbol` ⊤ -> `Symbol.for()` ⊤ ->
//! key ⊤ never starts. Unrelated namespace calls stay proven.
use super::*;

fn pairs_facts(src: &str) -> ProgramFacts {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut set = perry_hir::PatchedBuiltins::new();
    perry_hir::scan_patched_builtins(&module, &mut set);
    set.namespace_pairs = true;
    perry_hir::set_patched_builtins(std::sync::Arc::new(set));
    let hir = perry_hir::lower_module(&module, "t", "t.ts");
    perry_hir::clear_patched_builtins();
    let hir = foreign_code(hir.expect("lowers"));
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    cfg.namespace_pairs = true;
    compute(&[("t.ts".to_string(), &hir)], &cfg)
}

/// Every site named `key` (calls when `call`), with its verdict.
fn sites(pf: &ProgramFacts, key: &str, call: bool) -> Vec<Verdict> {
    pf.sites
        .iter()
        .filter(|s| s.key == key && s.is_call == call)
        .map(|s| s.verdict.clone())
        .collect()
}

const GLOBAL_UTILS: &str = r#"
    const K = Symbol.for("opentelemetry.js.api.1");
    const g: any = globalThis;
    export function register(api: any) {
        g[K] = g[K] ?? { version: "1.9.0" };
        g[K].v = api;
        return true;
    }
    export function getGlobal() {
        return g[K]?.v;
    }
    register({ diag: 1 });
    const keys = Object.keys({ a: 1, b: 2 });
    console.log(JSON.stringify(keys), getGlobal());
"#;

/// RED: the `Symbol.for`-keyed store leaves every namespace call proven and
/// the read back through the key proven.
#[test]
fn symglob1_symbol_for_keyed_global_store_keeps_calls_proven() {
    let pf = pairs_facts(GLOBAL_UTILS);
    for (key, call) in [
        ("keys", true),
        ("stringify", true),
        ("log", true),
        ("v", false),
    ] {
        let v = sites(&pf, key, call);
        assert!(!v.is_empty(), "{key}: no site");
        assert!(
            v.iter().all(|v| !matches!(v, Verdict::No(_))),
            "{key}: {v:?}"
        );
    }
}

/// KEEP: another store into the global object under a String key the facts
/// cannot name may replace `Symbol`: the namespace calls are not all proven.
#[test]
fn symglob1_unknown_key_global_store_stays_any_key() {
    let src = format!(
        "{GLOBAL_UTILS}\ndeclare const process: any; const s: string = process.argv[2]; \
         g[s] = (x: any) => x;"
    );
    let pf = pairs_facts(&src);
    let all_proven = ["keys", "stringify"].iter().all(|key| {
        sites(&pf, key, true)
            .iter()
            .all(|v| !matches!(v, Verdict::No(_)))
    });
    assert!(!all_proven, "an unknown String key may name Object or JSON");
}
