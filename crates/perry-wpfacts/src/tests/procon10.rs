//! PROCON10 (RTOBJ26 S5): a program store onto `process` (next.js
//! `server/web/globals.js` enhanceGlobals: `process.env =
//! global.process.env`). The value stored is the realm's own value of that
//! key (perry-runtime's `process.env` object, `js_process_env`), which the
//! runtime already holds there: the store hands the runtime nothing new, so
//! it escapes nothing (`tok_store`'s `retained`, as for the global object's
//! keys). Its `global.process = process` stores the realm's own `process`
//! object back on the global object (`global_namespace_birth`). Any other
//! value stored on `process`, or as the global `process`, keeps the E20 rule.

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

const H: &str = "class H { v: any = 0; }\nconst h = new H();\n";

/// The next.js store: no TOP.
#[test]
fn process_env_store_back_creates_no_top() {
    let src = format!(
        "{H}function enhanceGlobals() {{\n\
           if ((process as any) !== (globalThis as any).process) {{\n\
             (process as any).env = (globalThis as any).process.env;\n\
             (globalThis as any).process = process;\n\
           }}\n\
         }}\nenhanceGlobals();\nh.v = process.env.HOME;\nconsole.log(h.v);\n"
    );
    let stops = stop_blocks(&src);
    assert!(stops.is_empty(), "{stops:#?}");
}

/// Another value stored there escapes (E20): its field may be written by
/// code the analysis does not see.
#[test]
fn process_store_of_another_value_escapes() {
    for key in ["env", "argv", "appState"] {
        let src = format!(
            "{H}const o: any = {{ a: 1 }};\n(process as any).{key} = o;\n\
             h.v = o.a;\nconsole.log(h.v);\n"
        );
        let pf = facts(&src);
        let v = &field(tmpl(&pf, "H"), "v").kind;
        assert!(v.top, "{key}: {v:?}");
    }
}

/// Another value stored as the global `process` escapes (E20).
#[test]
fn global_process_store_of_another_value_escapes() {
    let src = format!(
        "{H}const o: any = {{ a: 1 }};\n(globalThis as any).process = o;\n\
         h.v = o.a;\nconsole.log(h.v);\n"
    );
    let pf = facts(&src);
    let v = &field(tmpl(&pf, "H"), "v").kind;
    assert!(v.top, "{v:?}");
}
