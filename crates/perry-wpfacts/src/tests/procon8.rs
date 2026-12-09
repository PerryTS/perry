//! PROCON8: a computed read of the global object after the program
//! installed an accessor on it (next.js `fast-set-immediate.external.js`:
//! `globalThis[Symbol.for(..)] ?? (globalThis[Symbol.for(..)] = {..})`
//! after `Object.defineProperty(globalThis, "WebSocket", {get, set})`).
//! ECMA-262 10.1.8.1 OrdinaryGet: the read yields a data property's value,
//! or for an accessor property the getter's result with the receiver.

use super::*;

fn stop_blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

/// The procon3 define: a guarded install of a getter and a setter whose
/// body redefines the key as a data property.
const DEFINE: &str = r#"
class WS { u: string; constructor(u: string) { this.u = u; } }
const ws = new WS("x");
class Other { k: number = 1; }
function load(): any { return { WebSocket: ws }; }
if (typeof (globalThis as any).WebSocket !== "function") {
    Object.defineProperty(globalThis, "WebSocket", {
        configurable: true,
        get() { return load().WebSocket; },
        set(value: any) {
            Object.defineProperty(globalThis, "WebSocket", {
                configurable: true,
                writable: true,
                value,
            });
        },
    });
}
class H { v: any = 0; }
const h = new H();
"#;

/// Computed reads: a registered symbol (the next.js form) and a string
/// key the solver cannot name.
const READS: [&str; 2] = [
    "(globalThis as any)[Symbol.for(\"next.originals\")]",
    "(globalThis as any)[String(Date.now())]",
];

/// The define and a computed read of the global object create no ⊤.
#[test]
fn computed_global_read_after_accessor_creates_no_top() {
    for r in READS {
        let src = format!("{DEFINE}h.v = {r};\nconsole.log(h.v);\n");
        let stops = stop_blocks(&src);
        assert!(stops.is_empty(), "{r}: {stops:#?}");
    }
}

/// A computed read that may name the key runs the getter (10.1.8.1
/// step 5-7): it may yield the getter's result.
#[test]
fn computed_global_read_runs_the_getter() {
    let r = "(globalThis as any)[String(Date.now())]";
    let pf = facts(&format!("{DEFINE}h.v = {r};\nconsole.log(h.v);\n"));
    let v = field(tmpl(&pf, "H"), "v");
    assert!(
        !v.kind.top && v.kind.objs.iter().any(|o| o.ends_with(":WS")),
        "{r}: {:?}\n{}",
        v.kind,
        pf.dump_text()
    );
}

/// The next.js form: the computed read guards a computed store of a fresh
/// object; a later computed read sees it (and no ⊤).
#[test]
fn computed_global_store_then_read_sees_the_value() {
    let src = format!(
        "{DEFINE}const K = Symbol.for(\"next.originals\");\n\
         const o: any = (globalThis as any)[K] ?? ((globalThis as any)[K] = new Other());\n\
         h.v = o;\nconsole.log(h.v);\n"
    );
    let stops = stop_blocks(&src);
    assert!(stops.is_empty(), "{stops:#?}");
    let pf = facts(&src);
    let v = field(tmpl(&pf, "H"), "v");
    assert!(
        !v.kind.top && v.kind.objs.iter().any(|o| o.ends_with(":Other")),
        "{:?}\n{}",
        v.kind,
        pf.dump_text()
    );
}

/// A store of the key runs the setter, whose data define puts the value
/// under the key: a computed read that may name the key sees it (no ⊤).
#[test]
fn computed_global_read_after_setter_store_sees_the_value() {
    let r = "(globalThis as any)[String(Date.now())]";
    let src = format!(
        "{DEFINE}(globalThis as any).WebSocket = new Other();\nh.v = {r};\nconsole.log(h.v);\n"
    );
    let stops = stop_blocks(&src);
    assert!(stops.is_empty(), "{stops:#?}");
    let pf = facts(&src);
    let v = field(tmpl(&pf, "H"), "v");
    assert!(
        !v.kind.top && v.kind.objs.iter().any(|o| o.ends_with(":Other")),
        "{:?}\n{}",
        v.kind,
        pf.dump_text()
    );
}
