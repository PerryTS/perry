//! DFPROXY1 (2026-12-16): an Array.prototype method run with `this` a Proxy
//! performs on it the internal methods its algorithm lists (ECMA-262
//! 23.1.3): HasProperty of an index before the read for `every`, `some`,
//! `forEach`, `map`, `filter`, `reduce`, `indexOf`, `reverse`, `sort`,
//! `splice`, ... (the `has` trap, 10.5.7), Get and Set of an index (the
//! `get` / `set` traps, 10.5.8 / 10.5.9). The trap bodies must be reachable.
use super::*;

fn trap_inactive(trap: &str, call: &str) -> bool {
    let src = format!(
        "function hasTrap(t: any, k: any): boolean {{ return Reflect.has(t, k); }}\n\
function setTrap(t: any, k: any, v: any, r: any): boolean {{ return Reflect.set(t, k, v, r); }}\n\
const px: any = new Proxy([3, 1, 2] as any, {{ has: hasTrap, set: setTrap }});\n\
const lim = Number(process.argv[2]);\n\
console.log({call});\n"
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
    assert!(pf.body_reach.complete, "{call}");
    pf.body_reach
        .inactive(&("t.ts".to_string(), id, String::new()))
}

#[test]
fn array_methods_run_the_has_trap() {
    for call in [
        "px.every((v: number) => v < lim)",
        "px.some((v: number) => v > lim)",
        "px.map((v: number) => v + lim)",
        "px.indexOf(lim)",
        "px.slice(0, lim)",
        "Array.prototype.forEach.call(px, (v: number) => v + lim)",
    ] {
        assert!(
            !trap_inactive("hasTrap", call),
            "has trap unreachable for {call}"
        );
    }
}

#[test]
fn array_mutators_run_the_set_trap() {
    for call in [
        "px.reverse()",
        "px.sort()",
        "px.fill(lim)",
        "px.copyWithin(0, 1)",
    ] {
        assert!(
            !trap_inactive("setTrap", call),
            "set trap unreachable for {call}"
        );
    }
}

// The control: methods whose algorithm only Gets the indices (`includes`,
// `at`, `join`) never call HasProperty or Set, so both traps stay inactive.
#[test]
fn array_readers_run_no_has_or_set_trap() {
    for call in ["px.includes(lim)", "px.at(lim)", "px.join()"] {
        assert!(
            trap_inactive("hasTrap", call),
            "has trap reached for {call}"
        );
        assert!(
            trap_inactive("setTrap", call),
            "set trap reached for {call}"
        );
    }
}
