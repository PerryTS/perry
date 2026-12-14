//! R-REQ-NAMES: `require(x)` / `import(x)` of a specifier no constant spells
//! returns only module objects the runtime's builtin resolver can return
//! (`supported_builtin_module_name`, perry-runtime process.rs): the modules
//! of `MODULE_BUILTIN_MODULES` it accepts. A realm namespace that is a
//! module's member (`node:crypto.webcrypto`, `node:fs.promises`) or a
//! global (`Temporal`, `navigator`) is never one; nor does a constant the
//! resolver rejects (`crypto.constants`) name a builtin.

use super::*;

const REQ: &str = "import { createRequire } from \"node:module\";\n\
                   const R: any = createRequire(\"/app/dir/main.js\");\n";

fn module_receivers(src: &str) -> (Vec<String>, String) {
    let pf = facts(src);
    let r = site(&pf, "zz").receivers.clone();
    (r, pf.dump_text())
}

/// An unknown specifier: every requirable builtin module, no member or
/// global namespace.
#[test]
fn unknown_require_yields_no_sub_namespace() {
    let (r, dump) = module_receivers(&format!(
        "{REQ}const m: any = R(process.argv[2]);\nconsole.log(m.zz);\n"
    ));
    assert!(r.iter().any(|t| t.contains("node:crypto")), "{r:?}\n{dump}");
    assert!(r.iter().any(|t| t.contains("node:fs")), "{r:?}\n{dump}");
    // `require("os")` returns the CommonJS default namespace (perry-dispatch
    // `CJS_DEFAULT_NAMESPACE_MODULES`), `require("cluster")` its fixed one.
    for good in [
        "node:os.default",
        "node:url.default",
        "node:cluster.default",
    ] {
        assert!(r.iter().any(|t| t.contains(good)), "{good}: {r:?}\n{dump}");
    }
    for bad in [
        "node:crypto.webcrypto",
        "node:crypto.constants",
        "node:http.STATUS_CODES",
        "Temporal",
        "navigator",
    ] {
        assert!(!r.iter().any(|t| t.contains(bad)), "{bad}: {r:?}\n{dump}");
    }
}

/// A constant the resolver rejects names no builtin: `crypto.constants` is a
/// path specifier, not the `node:crypto` member of that name.
#[test]
fn constant_member_spelling_names_no_builtin() {
    let (r, dump) = module_receivers(&format!(
        "{REQ}const m: any = R(\"crypto.constants\");\nconsole.log(m.zz);\n"
    ));
    assert!(
        !r.iter().any(|t| t.contains("node:crypto")),
        "{r:?}\n{dump}"
    );
}

/// A dynamic `import()` of an unknown specifier: the same set.
#[test]
fn unknown_import_yields_no_sub_namespace() {
    let (r, dump) =
        module_receivers("import(process.argv[2]).then((m: any) => { console.log(m.zz); });\n");
    assert!(r.iter().any(|t| t.contains("node:crypto")), "{r:?}\n{dump}");
    for bad in [
        "node:crypto.webcrypto",
        "node:http.STATUS_CODES",
        "Temporal",
        "navigator",
    ] {
        assert!(!r.iter().any(|t| t.contains(bad)), "{bad}: {r:?}\n{dump}");
    }
}
