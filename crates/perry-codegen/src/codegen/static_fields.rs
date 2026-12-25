//! Module-entry registrations of classes that read no module binding.

use super::*;

/// Early static-field setup: registrations that don't read any
/// module-level binding's value (Error-extending classes, well-known
/// symbol method hooks). Safe to emit before `stmt::lower_stmts` —
/// values referenced are either compile-time constants (class ids,
/// function pointers) or computed entirely from `hir` metadata.
///
/// Static fields and static blocks are not initialized here: they run once per
/// evaluation of their class (15.7.14 steps 31-34), where HIR lowering puts
/// them.
pub(super) fn init_static_fields_early(
    ctx: &mut crate::expr::FnCtx<'_>,
    hir: &HirModule,
) -> Result<()> {
    // Phase C.3: register user classes that extend the built-in Error
    // (or any of its subclasses) with the runtime, so `instanceof Error`
    // walks the chain and returns true. Without this, `new HttpError(...)
    // instanceof Error` returns false because the runtime's
    // `EXTENDS_ERROR_REGISTRY` is empty for user classes.
    for c in &hir.classes {
        // Walk this class's extends_name chain; if any ancestor is a
        // built-in error subclass, register this class's id.
        let mut cur: Option<String> = c.extends_name.clone();
        let mut extends_error = false;
        let mut extends_data_view = false;
        let mut extends_typed_array = false;
        let mut depth = 0usize;
        while let Some(name) = cur {
            if matches!(
                name.as_str(),
                "Error"
                    | "TypeError"
                    | "RangeError"
                    | "ReferenceError"
                    | "SyntaxError"
                    | "URIError"
                    | "EvalError"
                    | "AggregateError"
            ) {
                extends_error = true;
                break;
            }
            if name == "DataView" {
                extends_data_view = true;
                break;
            }
            if crate::type_analysis::is_typed_array_class(&name) {
                extends_typed_array = true;
                break;
            }
            // Walk user-defined ancestor chain.
            if let Some(parent) = ctx.classes.get(&name) {
                cur = parent.extends_name.clone();
                depth += 1;
                if depth > 32 {
                    break;
                }
            } else {
                cur = None;
            }
        }
        if extends_error {
            if let Some(&cid) = ctx.class_ids.get(&c.name) {
                let cid_str = cid.to_string();
                ctx.block().call_void(
                    "js_register_class_extends_error",
                    &[(crate::types::I32, &cid_str)],
                );
            }
        }
        if extends_data_view {
            if let Some(&cid) = ctx.class_ids.get(&c.name) {
                let cid_str = cid.to_string();
                ctx.block().call_void(
                    "js_register_class_extends_data_view",
                    &[(crate::types::I32, &cid_str)],
                );
            }
        }
        if extends_typed_array {
            if let Some(&cid) = ctx.class_ids.get(&c.name) {
                ctx.block().call_void(
                    "js_register_class_extends_typed_array",
                    &[(crate::types::I32, &cid.to_string())],
                );
            }
        }
    }
    // Well-known symbol class hooks: a top-level function
    // `__perry_wk_hasinstance_<class>` is a class hook (`get
    // [Symbol.toStringTag]` is an ordinary symbol-keyed member).
    // Scan `hir.functions`, compute the LLVM symbol via `scoped_fn_name`,
    // and emit `js_register_class_<hook>(class_id, ptrtoint(@func, i64))`
    // at module init so the runtime's `js_instanceof` / `js_object_to_string`
    // can dispatch through them.
    let module_prefix = ctx.strings.module_prefix().to_string();
    for f in &hir.functions {
        let (registrar, class_name): (&str, &str) =
            if let Some(rest) = f.name.strip_prefix("__perry_wk_hasinstance_") {
                ("js_register_class_has_instance", rest)
            } else {
                continue;
            };
        let Some(&cid) = ctx.class_ids.get(class_name) else {
            continue;
        };
        let cid_str = cid.to_string();
        let llvm_sym = crate::symbol_names::function(&module_prefix, &f.name);
        let func_ref = format!("@{}", llvm_sym);
        let blk = ctx.block();
        let func_ptr_i64 = blk.ptrtoint(&func_ref, I64);
        blk.call_void(
            registrar,
            &[(crate::types::I32, &cid_str), (I64, &func_ptr_i64)],
        );
    }
    Ok(())
}
