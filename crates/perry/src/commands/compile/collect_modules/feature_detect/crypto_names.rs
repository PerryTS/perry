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
use perry_hir::{Expr, Module};

/// A read of the global `crypto` object or of a WebCrypto member under its
/// name, on any receiver (`crypto`, `globalThis.crypto`, `self.crypto`,
/// `x.subtle`): an over-approximation that costs only size.
fn is_webcrypto_name(name: &str) -> bool {
    matches!(name, "crypto" | "subtle" | "webcrypto")
}

fn reads(expr: &Expr) -> bool {
    match expr {
        Expr::PropertyGet { property, .. } if is_webcrypto_name(property) => return true,
        Expr::IndexGet { index, .. } | Expr::RegionOut { index, .. } if matches!(index.as_ref(), Expr::String(s) if is_webcrypto_name(s)) => {
            return true
        }
        Expr::Closure { body, .. } if super::stmts_any_expr(body, &mut reads) => return true,
        _ => {}
    }
    let mut found = false;
    walk_expr_children(expr, &mut |child| found |= reads(child));
    found
}

/// The module may read the global `crypto` object or a WebCrypto member by
/// name. The global object used as a value is added by the caller.
pub(super) fn module_reads_global_crypto(module: &Module) -> bool {
    super::module_any_expr(module, &mut reads)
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
