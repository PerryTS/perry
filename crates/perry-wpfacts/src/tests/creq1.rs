//! CREQ1: `node:module.createRequire` called as its function value (the
//! perry-cjs support module's `__perry_cjs_support_create_require(path)`, an
//! import alias; `const c = M.createRequire; c(path)`) returns the program's
//! `require` (perry-runtime module_require.rs `js_module_create_require`):
//! a call of it resolves per specifier, its `resolve` / `cache` /
//! `extensions` / `main` are the loader's. No ⊤ (the nextjs first ⊤ after
//! RESPGET1: `reloader = __perry_cjs_support_create_require(".../[turbopack]_runtime.js")`).

use super::*;

/// The createRequire call forms; each binds `R` to the result.
const SHAPES: [&str; 3] = [
    // The perry-cjs support module's shape: an import alias called lazily.
    "import { createRequire as cr } from \"node:module\";\n\
     let req: any;\n\
     function get(): any { if (req === undefined) req = cr(\"/app/dir/main.js\"); return req; }\n\
     const R: any = get();\n",
    // The function value read off the module namespace, called.
    "import * as M from \"node:module\";\n\
     const c: any = M.createRequire;\n\
     const R: any = c(\"/app/dir/main.js\");\n",
    // Control: the direct call the HIR already lowers to the program's require.
    "import { createRequire } from \"node:module\";\n\
     const R: any = createRequire(\"/app/dir/main.js\");\n",
];

/// The result's members are the loader's own: a read of each is no ⊤ read.
#[test]
fn create_require_value_members_are_the_loaders() {
    for sh in SHAPES {
        for k in ["resolve", "cache", "extensions", "main"] {
            let pf = facts(&format!("{sh}const v: any = R.{k};\nconsole.log(v);\n"));
            let s = site(&pf, k);
            assert!(
                !s.top,
                "{sh}R.{k}: receiver is the program's require\n{}",
                pf.dump_text()
            );
        }
    }
}

/// A literal builtin specifier resolves to that module object: its member
/// is the module's native, the read no ⊤ read.
#[test]
fn create_require_value_literal_builtin_is_its_module() {
    for sh in SHAPES {
        let pf = facts(&format!(
            "{sh}const v: any = R(\"async_hooks\").createHook;\nconsole.log(v.size);\n"
        ));
        let s = site(&pf, "createHook");
        assert!(
            !s.top,
            "{sh}: R(\"async_hooks\") is node:async_hooks\n{}",
            pf.dump_text()
        );
        let r = &site(&pf, "size").receivers;
        assert!(r.iter().any(|t| t.contains("createHook")), "{sh}: {r:?}");
    }
}

/// A specifier of unknown value may name any builtin module (the loader
/// resolves builtins first): the member read holds each module's native.
#[test]
fn create_require_value_computed_spec_is_any_builtin() {
    for sh in SHAPES {
        let pf = facts(&format!(
            "{sh}const v: any = R(process.argv[2]).createHook;\nconsole.log(v.size);\n"
        ));
        let r = &site(&pf, "size").receivers;
        assert!(r.iter().any(|t| t.contains("createHook")), "{sh}: {r:?}");
    }
}
