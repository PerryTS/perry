//! PROCON4: the own properties of a host object the realm declares
//! (`console`: native_module.rs `js_create_native_module_namespace`, its one
//! birth declared with every own key, attributes and value) are that
//! declaration: `Object.getOwnPropertyDescriptor(console, name)` (ECMA-262
//! 20.1.2.8 -> 10.1.5.1 OrdinaryGetOwnProperty -> 6.2.6.4
//! FromPropertyDescriptor) gives the declared method as `value`, or
//! `undefined` for a key the declaration does not hold; a copy of its own
//! values (`Object.values`, 20.1.2.24) reads the same. next's console patch
//! (next/dist/server/node-environment-extensions/console-dim.external.js
//! `patchConsoleMethod`: read the descriptor, wrap its value, define the
//! wrapper back) creates no unknown value (the nextjs first ⊤ after PROCON3:
//! "own values of an unmodeled object [rule owndescvalues]").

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

/// next's patch: the descriptor of a console method under a key the caller
/// passes, its value wrapped and defined back onto console.
const PATCH: &str = r#"
class H { v: any = 0; d: any = 0; }
const h = new H();
function patchConsoleMethod(methodName: string) {
    const descriptor: any = Object.getOwnPropertyDescriptor(console, methodName);
    h.d = descriptor;
    if (descriptor && (descriptor.configurable || descriptor.writable) && typeof descriptor.value === "function") {
        const originalMethod = descriptor.value;
        h.v = originalMethod;
        const originalName = Object.getOwnPropertyDescriptor(originalMethod, "name");
        const wrapperMethod = function (this: any, ...args: any[]) {
            return originalMethod.apply(this, args);
        };
        if (originalName) {
            Object.defineProperty(wrapperMethod, "name", originalName);
        }
        Object.defineProperty(console, methodName, { value: wrapperMethod });
    }
}
patchConsoleMethod("error");
patchConsoleMethod("log");
patchConsoleMethod("warn");
"#;

/// The patch and a later call of a patched method create no ⊤.
#[test]
fn console_descriptor_patch_creates_no_top() {
    let src = format!("{PATCH}console.log(\"x\");\nconsole.error(h.v);\n");
    let stops = stop_blocks(&src);
    assert!(stops.is_empty(), "{stops:#?}");
}

/// The descriptor's value is the declared console method (a function),
/// nothing unknown; the descriptor itself is an object or undefined.
#[test]
fn console_descriptor_value_is_the_declared_method() {
    let pf = facts(&format!("{PATCH}console.log(h.v, h.d);\n"));
    let v = field(tmpl(&pf, "H"), "v");
    assert!(
        !v.kind.top && v.kind.funcs > 0,
        "{:?}\n{}",
        v.kind,
        pf.dump_text()
    );
    let d = field(tmpl(&pf, "H"), "d");
    assert!(!d.kind.top, "{:?}\n{}", d.kind, pf.dump_text());
}

/// A copy of console's own values (`Object.values`, `{...console}`) reads
/// the declared methods and what the program stored: no ⊤.
#[test]
fn console_own_values_create_no_top() {
    for form in ["Object.values(console)[0]", "({ ...console } as any).log"] {
        let src = format!(
            "class H {{ v: any = 0; }}\nconst h = new H();\nh.v = {form};\nconsole.log(h.v);\n"
        );
        let stops = stop_blocks(&src);
        assert!(stops.is_empty(), "{form}: {stops:#?}");
        let pf = facts(&src);
        let v = field(tmpl(&pf, "H"), "v");
        assert!(!v.kind.top, "{form}: {:?}\n{}", v.kind, pf.dump_text());
    }
}
