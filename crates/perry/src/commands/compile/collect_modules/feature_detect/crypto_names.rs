//! Whether a module may reach the global `crypto` object (WebCrypto) by name.
//!
//! perry-stdlib's crypto install (`js_stdlib_install_crypto`) registers the
//! name routers (`js_crypto_native_dispatch`, `js_webcrypto_native_dispatch`)
//! and the handle arms of the crypto family. The runtime calls a router only
//! for a member it resolves by name: through the materialized `node:crypto`
//! namespace (codegen emits `js_nm_install_crypto`, which the link stage reads
//! from the compiled objects), through a builtin module obtained by a run-time
//! name (the loader-hook fact), or through the global `crypto` object, which
//! this module detects. Every crypto value the runtime dispatches through the
//! install is born in perry-stdlib, and its birth installs it.
use perry_hir::walker::walk_expr_children;
use perry_hir::{Export, Expr, ImportSpecifier, Module};

/// A read of the global `crypto` object or of a WebCrypto member under its
/// name, on any receiver (`crypto`, `globalThis.crypto`, `self.crypto`,
/// `x.subtle`): an over-approximation that costs only size.
fn is_webcrypto_name(name: &str) -> bool {
    matches!(name, "crypto" | "subtle" | "webcrypto")
}

/// The value of the named import `webcrypto`, as lowering reads it.
fn is_webcrypto_binding(expr: &Expr) -> bool {
    matches!(expr, Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }
        if matches!(callee.as_ref(), Expr::ExternFuncRef { name, .. } if name == "js_native_module_named_esm_export_value")
            && matches!(args.as_slice(), [Expr::String(source), Expr::String(name)]
                if source.strip_prefix("node:").unwrap_or(source) == "crypto" && name == "webcrypto"))
}

fn reads(expr: &Expr) -> bool {
    match expr {
        // The runtime has `getRandomValues` itself: a program that uses the
        // binding for nothing else needs no router.
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }
            if matches!(callee.as_ref(), Expr::PropertyGet { object, property, .. }
                if property == "getRandomValues" && is_webcrypto_binding(object)) =>
        {
            return args.iter().any(reads);
        }
        _ if is_webcrypto_binding(expr) => return true,
        Expr::PropertyGet { property, .. } if is_webcrypto_name(property) => return true,
        Expr::IndexGet { index, .. } | Expr::RegionOut { index, .. } if matches!(index.as_ref(), Expr::String(s) if is_webcrypto_name(s)) =>
        {
            return true;
        }
        Expr::Closure { body, .. } if super::stmts_any_expr(body, &mut reads) => return true,
        _ => {}
    }
    let mut found = false;
    walk_expr_children(expr, &mut |child| found |= reads(child));
    found
}

/// `import { subtle } from "node:crypto"`, or an export of `subtle` or
/// `webcrypto` from there: another module uses that binding.
fn names_webcrypto(module: &Module) -> bool {
    let exports = |binding: &str| {
        module
            .exports
            .iter()
            .any(|export| matches!(export, Export::Named { local, .. } if local == binding))
    };
    module.imports.iter().any(|import| {
        !import.type_only
            && !import.runtime_erased
            && import
                .source
                .strip_prefix("node:")
                .unwrap_or(&import.source)
                == "crypto"
            && import.specifiers.iter().any(|specifier| {
                matches!(specifier, ImportSpecifier::Named { imported, local }
                    if imported == "subtle" || (imported == "webcrypto" && exports(local)))
            })
    })
}

/// The module may read the global `crypto` object or a WebCrypto member by
/// name. The global object used as a value is added by the caller.
pub(super) fn module_reads_global_crypto(module: &Module) -> bool {
    // Lowering reads each named import once in a statement of its own, which
    // checks that the export exists.
    names_webcrypto(module)
        || super::usage::module(module, &mut |expr, discarded| {
            !(discarded && is_webcrypto_binding(expr)) && reads(expr)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_hir::Stmt;

    fn module_with(expr: Expr) -> Module {
        let mut module = Module::new("crypto-names.ts");
        module.init.push(Stmt::Expr(expr));
        module
    }

    fn get(object: Expr, property: &str) -> Expr {
        Expr::PropertyGet {
            object: Box::new(object),
            property: property.into(),
            byte_offset: 0,
            byte_end: 0,
        }
    }

    #[test]
    fn a_member_call_by_name_reads_no_global_crypto() {
        let call = Expr::NativeMethodCall {
            module: "crypto".into(),
            class_name: None,
            method: "createHash".into(),
            object: None,
            args: vec![Expr::String("sha256".into())],
            byte_offset: 0,
        };
        assert!(!module_reads_global_crypto(&module_with(call)));
        assert!(!module_reads_global_crypto(&module_with(get(
            Expr::NativeModuleRef("crypto".into()),
            "createHash"
        ))));
    }

    fn lowered(source: &str) -> Module {
        let ast = perry_parser::parse_typescript(source, "crypto-names.ts").expect("parses");
        perry_hir::lower_module(&ast, "crypto-names", "crypto-names.ts").expect("lowers")
    }

    #[test]
    fn a_named_import_that_uses_more_than_random_values_is_a_read() {
        for source in [
            "import { webcrypto } from 'node:crypto'; webcrypto.randomUUID();",
            "import { createHash, webcrypto as web } from 'crypto'; web.randomUUID();",
            "import { subtle } from 'node:crypto'; subtle.digest('SHA-1', new Uint8Array(1));",
            "import { webcrypto } from 'node:crypto'; const web = webcrypto; web.getRandomValues(buf);",
            "import { webcrypto } from 'node:crypto'; use(webcrypto.getRandomValues);",
            "import { webcrypto } from 'node:crypto'; webcrypto.getRandomValues(use(webcrypto));",
            "import { webcrypto } from 'node:crypto'; function id() { return () => webcrypto.randomUUID(); }",
            "export { webcrypto } from 'node:crypto';",
            "export { webcrypto as web } from 'node:crypto';",
            "import { webcrypto } from 'node:crypto'; export { webcrypto };",
            "import { webcrypto } from 'node:crypto'; export default webcrypto;",
        ] {
            assert!(module_reads_global_crypto(&lowered(source)), "{source}");
        }
        for source in [
            "import { randomUUID } from 'node:crypto'; randomUUID();",
            // ID packages use nothing else, and the runtime has the function.
            "import { webcrypto as crypto } from 'node:crypto'; crypto.getRandomValues(buf);",
            "import { webcrypto } from 'node:crypto'; webcrypto.getRandomValues(new Uint8Array(8));",
            "import { webcrypto as web } from 'crypto'; const fill = (b) => web.getRandomValues(b); fill(buf);",
            "import { webcrypto } from './own-crypto'; webcrypto();",
            "import type { webcrypto } from 'node:crypto'; let x: typeof webcrypto;",
        ] {
            assert!(!module_reads_global_crypto(&lowered(source)), "{source}");
        }
    }

    #[test]
    fn the_global_crypto_or_a_webcrypto_member_is_a_read() {
        assert!(module_reads_global_crypto(&module_with(get(
            Expr::GlobalThisExpr,
            "crypto"
        ))));
        assert!(module_reads_global_crypto(&module_with(get(
            Expr::GlobalGet(0),
            "crypto"
        ))));
        assert!(module_reads_global_crypto(&module_with(get(
            get(Expr::GlobalGet(0), "crypto"),
            "subtle"
        ))));
    }
}
