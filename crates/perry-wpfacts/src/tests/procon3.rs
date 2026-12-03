//! PROCON3: an accessor the program installs on the global object under a
//! key the realm declares (`Object.defineProperty(globalThis, "WebSocket",
//! { get, set })`, next/dist/server/node-environment-baseline.js) replaces
//! the realm's property (ECMA-262 10.1.6.3 ValidateAndApplyPropertyDescriptor,
//! 20.1.2.4 Object.defineProperty). A read of the key calls the getter with
//! the global object as receiver (10.1.8.1 OrdinaryGet), a store calls the
//! setter (10.1.9.2 OrdinarySet): both are the program's accessor, run as
//! the holder's accessor group does. The realm's own value stays (a read
//! before the define). No unknown value (the nextjs first ⊤ after PROCON2:
//! "member of a builtin prototype written through ⊤ [rule accinstall]").

use super::*;

/// Every STOP block of a facts-only solve of `src`.
fn stop_blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

/// The baseline's define: a guarded install of a getter and a setter whose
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

/// The read forms: through `globalThis`, and the bare global name.
const READS: [&str; 2] = ["(globalThis as any).WebSocket", "WebSocket"];

/// The define and a read of the key create no ⊤.
#[test]
fn global_accessor_define_creates_no_top() {
    for r in READS {
        let src = format!("{DEFINE}h.v = {r};\nconsole.log(h.v);\n");
        let stops = stop_blocks(&src);
        assert!(stops.is_empty(), "{r}: {stops:#?}");
    }
}

/// A read of the key yields what the getter returns (here an instance, to name it), called
/// with the global object as receiver, and nothing unknown.
#[test]
fn global_accessor_read_runs_the_getter() {
    for r in READS {
        let pf = facts(&format!("{DEFINE}h.v = {r};\nconsole.log(h.v);\n"));
        let v = field(tmpl(&pf, "H"), "v");
        assert!(
            !v.kind.top && v.kind.objs.iter().any(|o| o.ends_with(":WS")),
            "{r}: {:?}\n{}",
            v.kind,
            pf.dump_text()
        );
    }
}

/// A store of the key runs the setter: its data define puts the stored
/// value under the key, and a later read sees it (and still no ⊤).
#[test]
fn global_accessor_store_runs_the_setter() {
    for r in READS {
        let src = format!(
            "{DEFINE}(globalThis as any).WebSocket = new Other();\nh.v = {r};\nconsole.log(h.v);\n"
        );
        let stops = stop_blocks(&src);
        assert!(stops.is_empty(), "{r}: {stops:#?}");
        let pf = facts(&src);
        let v = field(tmpl(&pf, "H"), "v");
        assert!(
            !v.kind.top && v.kind.objs.iter().any(|o| o.ends_with(":Other")),
            "{r}: {:?}\n{}",
            v.kind,
            pf.dump_text()
        );
    }
}

/// A process method the realm declares under the module
/// (`node:process.availableMemory`, `constrainedMemory`), called as its
/// function value: the declaration the process object's own property names
/// runs (a number), as for `process.cwd`. No ⊤, and the result is a number.
#[test]
fn module_declared_process_methods_value_calls_create_no_top() {
    for name in ["availableMemory", "constrainedMemory"] {
        let src = format!(
            r#"
            class H {{ v: any = 0; }}
            const h = new H();
            const f: any = process.{name};
            const g: any = require("process").{name};
            h.v = f() + g() + (0, process.{name})();
            console.log(h.v);
        "#
        );
        let stops = stop_blocks(&src);
        assert!(stops.is_empty(), "{name}: {stops:#?}");
        let pf = facts(&src);
        let v = field(tmpl(&pf, "H"), "v");
        assert!(!v.kind.top, "{name}: {:?}\n{}", v.kind, pf.dump_text());
    }
}
