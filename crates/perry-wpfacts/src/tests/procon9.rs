//! PROCON9: a program store onto `Module.prototype` (next.js
//! `require-hook.js`: `mod.prototype.require = function (request) {..}`,
//! `mod = require('module')`). perry-runtime never reads
//! `Module.prototype.require` by name at run time: compiled code resolves
//! `require(..)` statically, and the runtime's own `require` functions
//! (the module instance's `require`, `createRequire`) load through
//! `js_module_instance_require`, which reads no member of the prototype.
//! So the store is the program's write of that object; program reads see
//! the stored function (ECMA-262 10.1.8.1 OrdinaryGet). (The store's own
//! E20 sink: S3, below.)

use super::*;

fn stop_blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    cfg.explain = std::env::var_os("PROCON9_EXPLAIN").is_some();
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

/// The two ways the program names the `module` namespace.
const HEADS: [&str; 2] = [
    "import * as modns from \"node:module\";\nconst mod: any = (modns as any).default ?? modns;\n",
    "const mod: any = require(\"module\");\n",
];

/// The next.js hook: keep the original, replace it with a closure that
/// forwards to it.
const HOOK: &str = r#"
const originalRequire = mod.prototype.require;
mod.prototype.require = function (this: any, request: string) {
    if (request.endsWith(".shared-runtime")) {
        return originalRequire.call(this, "next/" + request);
    }
    return originalRequire.call(this, request);
};
class H { v: any = 0; }
const h = new H();
"#;

/// A later program read of the member sees the stored function.
#[test]
fn module_prototype_require_read_sees_the_store() {
    for head in HEADS {
        let pf = facts(&format!(
            "{head}{HOOK}h.v = mod.prototype.require;\nconsole.log(h.v);\n"
        ));
        let v = field(tmpl(&pf, "H"), "v");
        assert!(
            !v.kind.top && v.kind.funcs > 0,
            "{head}: {:?}\n{}",
            v.kind,
            pf.dump_text()
        );
    }
}

/// The data value of `Module.prototype`'s own `require` descriptor: the
/// runtime builds that prototype with exactly the properties its realm
/// declaration lists (module_cjs.rs `module_cjs_prototype_value`), so the
/// value is the declared method or what the program stored, never ⊤.
#[test]
fn module_prototype_descriptor_value_is_declared() {
    for head in HEADS {
        let src = format!(
            "{head}class H {{ v: any = 0; }}\nconst h = new H();\n\
             const d: any = Object.getOwnPropertyDescriptor(mod.prototype, \"require\");\n\
             h.v = d.value;\nconsole.log(h.v);\n"
        );
        let stops = stop_blocks(&src);
        assert!(stops.is_empty(), "{head}: {stops:#?}");
        let pf = facts(&src);
        let v = &field(tmpl(&pf, "H"), "v").kind;
        assert!(
            !v.top && (v.funcs > 0 || v.builtin_objs > 0),
            "{head}: {v:?}"
        );
    }
}

/// The replacement escapes nowhere: no ⊤.
#[test]
fn module_prototype_require_store_creates_no_top() {
    for head in HEADS {
        let stops = stop_blocks(&format!("{head}{HOOK}console.log(h.v);\n"));
        assert!(stops.is_empty(), "{head}: {stops:#?}");
    }
}

/// S4: the realm's own `Module.prototype.require` called with a receiver
/// (the hook's `originalRequire.call(this, request)`): perry-runtime
/// `js_module_instance_require` reads the receiver's `filename` / `id` and
/// calls the program's require with the specifier, so a literal builtin
/// specifier gives that module's object, no ⊤.
#[test]
fn module_prototype_require_call_is_the_program_require() {
    for head in HEADS {
        let src = format!(
            "{head}{HOOK}const r: any = originalRequire.call({{ filename: \"/a.js\" }}, \"node:path\");\n\
             h.v = r.join;\nconsole.log(h.v);\n"
        );
        let stops = stop_blocks(&src);
        assert!(stops.is_empty(), "{head}: {stops:#?}");
        let pf = facts(&src);
        let v = &field(tmpl(&pf, "H"), "v").kind;
        assert!(!v.top, "{head}: {v:?}");
    }
}
