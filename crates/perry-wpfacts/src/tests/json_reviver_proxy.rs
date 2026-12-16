//! DFPROXY1 (2026-12-16): JSON.parse with a reviver walks every object
//! value of the tree (InternalizeJSONProperty, ECMA-262 25.5.1.1), also one
//! the reviver stored into a holder ahead of the walk. On a Proxy that is
//! its `ownKeys` / `getOwnPropertyDescriptor` / `get` traps, and per key
//! its `deleteProperty` trap (an undefined result) or its `defineProperty`
//! trap (CreateDataProperty of the result). The trap bodies must be
//! reachable.
use super::*;

fn trap_inactive(trap: &str, reviver: &str) -> bool {
    let src = format!(
        "function defineTrap(t: any, k: any, d: any): boolean {{ return Reflect.defineProperty(t, k, d); }}\n\
function deleteTrap(t: any, k: any): boolean {{ return Reflect.deleteProperty(t, k); }}\n\
function keysTrap(t: any): any {{ return Reflect.ownKeys(t); }}\n\
const px: any = new Proxy({{ a: 1 }} as any, {{ defineProperty: defineTrap, deleteProperty: deleteTrap, ownKeys: keysTrap }});\n\
console.log(px.a, JSON.parse(String(process.argv[2]), {reviver}));\n"
    );
    let m = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&m, "t", "t.ts").expect("lowers");
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == trap)
        .expect("trap")
        .id;
    let pf = facts(&src);
    assert!(pf.body_reach.complete, "{reviver}");
    pf.body_reach
        .inactive(&("t.ts".to_string(), id, String::new()))
}

const STORES: &str =
    "function (this: any, k: string, v: any) { if (k === \"0\") this[1] = px; return v; }";
const DROPS: &str =
    "function (this: any, k: string, v: any) { if (k === \"0\") this[1] = px; return undefined; }";

#[test]
fn reviver_walk_runs_the_proxy_traps() {
    assert!(
        !trap_inactive("defineTrap", STORES),
        "defineProperty trap unreachable"
    );
    assert!(
        !trap_inactive("keysTrap", STORES),
        "ownKeys trap unreachable"
    );
    assert!(
        !trap_inactive("deleteTrap", DROPS),
        "deleteProperty trap unreachable"
    );
}

// The control: a reviver that never puts the Proxy into the tree walks no
// Proxy (the Proxy is only read by the program itself).
#[test]
fn reviver_without_the_proxy_runs_no_trap() {
    let plain = "function (k: string, v: any) { return k === \"\" ? v : String(v); }";
    for trap in ["defineTrap", "deleteTrap", "keysTrap"] {
        assert!(
            trap_inactive(trap, plain),
            "{trap} reached without the Proxy in the tree"
        );
    }
}
