//! Bound each guarded body's expanded size times its physical direct-call sites.
//!
//! A body with a few top-level HIR statements can contain large nested loops.
//! The per-body admission limit alone also misses a small adapter whose early
//! inline callee is large. This is a local admission bound, not a module-wide
//! cap: distinct admitted adapters can multiply a shared callee transitively.
//! The call sites are counted once for the module: a scan of every
//! instruction for each guarded body is quadratic in the module's size.

use std::collections::HashMap;

use crate::{function::LlFunction, inst::LlInst, module::LlModule};

use super::{
    GUARDED_SPECIALIZATION_PREINLINE_MAX_IR_BYTES, guarded_specialization_source_small_max_ir_bytes,
};

// A recursive or unusually deep unconditional-inline chain is not a bounded
// leaf. LLVM can still consider ordinary inlining after this admission fails.
const MAX_EXPANSION_DEPTH: usize = 16;

fn raw_callee(line: &str) -> Option<&str> {
    let line = line.trim();
    let call = line
        .strip_prefix("call ")
        .or_else(|| line.strip_prefix("invoke "))
        .or_else(|| line.split_once(" call ").map(|(_, rest)| rest))
        .or_else(|| line.split_once(" invoke ").map(|(_, rest)| rest))?;
    if call.contains(" noinline") || call.contains(" asm ") {
        return None;
    }
    let (_, after) = call.split_once('@')?;
    if let Some(quoted) = after.strip_prefix('"') {
        let (name, rest) = quoted.split_once('"')?;
        return rest.starts_with('(').then_some(name);
    }
    let (name, _) = after.split_once('(')?;
    // An indirect call can have a global-valued argument. That is not its
    // direct target; compiler-produced symbols do not contain whitespace.
    (!name.chars().any(char::is_whitespace)).then_some(name)
}

fn callees(function: &LlFunction) -> impl Iterator<Item = &str> {
    function
        .blocks()
        .iter()
        .flat_map(|block| block.insts())
        .filter_map(|inst| match inst {
            LlInst::Call {
                callee,
                no_inline: false,
                ..
            } => Some(callee.as_str()),
            LlInst::Raw(line) => raw_callee(line),
            _ => None,
        })
}

fn expanded_bytes(module: &LlModule, function: &LlFunction, depth: usize, limit: usize) -> usize {
    let mut bytes = function.estimated_ir_bytes();
    if depth == 0 || bytes > limit {
        return limit.saturating_add(1);
    }
    for name in callees(function) {
        let Some(callee) = module.function_named(name) else {
            continue;
        };
        if !callee.pre_statepoint_inline || callee.no_inline {
            continue;
        }
        bytes = bytes.saturating_add(expanded_bytes(module, callee, depth - 1, limit));
        if bytes > limit {
            return limit.saturating_add(1);
        }
    }
    bytes
}

fn guarded(function: &LlFunction) -> bool {
    function.pre_statepoint_inline && function.guarded_preinline && !function.no_inline
}

/// How many direct calls the module has to each guarded body.
fn guarded_call_sites(module: &LlModule) -> HashMap<String, usize> {
    let mut sites: HashMap<String, usize> = module
        .diagnostic_functions()
        .filter(|function| guarded(function))
        .map(|function| (function.name.clone(), 0))
        .collect();
    if !sites.is_empty() {
        for callee in module.diagnostic_functions().flat_map(callees) {
            if let Some(n) = sites.get_mut(callee) {
                *n += 1;
            }
        }
    }
    sites
}

fn within_growth_budget(
    module: &LlModule,
    function: &LlFunction,
    sites: &HashMap<String, usize>,
) -> bool {
    let limit = guarded_specialization_source_small_max_ir_bytes()
        .max(GUARDED_SPECIALIZATION_PREINLINE_MAX_IR_BYTES);
    let bytes = expanded_bytes(module, function, MAX_EXPANSION_DEPTH, limit);
    // Preserve the original compact-leaf allowance. The raised arm pays for
    // each physical direct-call site, rather than granting the full allowance
    // per site. This does not count copies of those sites made by other
    // admitted callers, and compact expanded bodies retain their allowance.
    if bytes <= GUARDED_SPECIALIZATION_PREINLINE_MAX_IR_BYTES {
        return true;
    }
    if bytes > limit {
        return false;
    }
    sites[&function.name] <= limit / bytes
}

pub(in crate::codegen) fn apply(module: &mut LlModule) {
    // Removing an admission only decreases later expansion estimates. Thus
    // every retained guarded body still satisfies this local physical-site
    // bound in the final graph. This is not an aggregate copy-count bound. A
    // different declaration order may conservatively reject an additional
    // adapter; it cannot restore a rejected large callee or increase copying.
    // Admissions change below, call sites do not: one count serves the loop.
    let sites = guarded_call_sites(module);
    for index in 0..module.function_count() {
        let Some(function) = module.diagnostic_functions().nth(index) else {
            continue;
        };
        if guarded(function) && !within_growth_budget(module, function, &sites) {
            module.function_mut(index).unwrap().pre_statepoint_inline = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::DOUBLE;

    fn body(module: &mut LlModule, name: &str, size: usize) {
        let f = module.define_function(name, DOUBLE, vec![(DOUBLE, "%x".into())]);
        f.pre_statepoint_inline = true;
        f.guarded_preinline = true;
        let b = f.create_block("entry");
        for i in 0..size {
            b.emit_raw(format!("%n{i} = fadd double %x, 1.0"));
        }
        b.ret(DOUBLE, "%x");
    }

    fn caller(module: &mut LlModule, name: &str, callee: &str, count: usize) {
        let f = module.define_function(name, DOUBLE, vec![(DOUBLE, "%x".into())]);
        let b = f.create_block("entry");
        for _ in 0..count {
            b.call(DOUBLE, callee, &[(DOUBLE, "%x")]);
        }
        b.ret(DOUBLE, "%x");
    }

    fn admitted(module: &LlModule, name: &str) -> bool {
        module.function_named(name).unwrap().pre_statepoint_inline
    }

    #[test]
    fn large_body_budget_is_shared_by_all_direct_call_sites() {
        let mut module = LlModule::new("aarch64-apple-darwin");
        body(&mut module, "large", 1000);
        let bytes = module.function_named("large").unwrap().estimated_ir_bytes();
        assert!(bytes > GUARDED_SPECIALIZATION_PREINLINE_MAX_IR_BYTES);
        assert!(bytes < guarded_specialization_source_small_max_ir_bytes());
        caller(&mut module, "caller", "large", 4);
        assert!(admitted(&module, "large"));
        apply(&mut module);
        assert!(!admitted(&module, "large"));
    }

    #[test]
    fn useful_single_copy_and_original_small_leaves_stay_admitted() {
        let mut module = LlModule::new("aarch64-apple-darwin");
        body(&mut module, "large", 1000);
        body(&mut module, "small", 5);
        caller(&mut module, "one", "large", 1);
        caller(&mut module, "many", "small", 100);
        apply(&mut module);
        assert!(admitted(&module, "large"));
        assert!(admitted(&module, "small"));
    }

    #[test]
    fn small_adapter_cannot_hide_large_transitive_copying() {
        let mut module = LlModule::new("aarch64-apple-darwin");
        body(&mut module, "large", 1000);
        caller(&mut module, "adapter", "large", 1);
        module.function_mut(1).unwrap().pre_statepoint_inline = true;
        module.function_mut(1).unwrap().guarded_preinline = true;
        caller(&mut module, "many", "adapter", 4);
        apply(&mut module);
        assert!(admitted(&module, "large"));
        assert!(!admitted(&module, "adapter"));
    }

    #[test]
    fn distinct_adapters_share_a_leaf_under_the_local_physical_site_bound() {
        // A diamond can make four leaf copies even though each retained
        // body's expanded bytes times its physical call sites fits the
        // budget. Preserve this intentional local-policy limitation rather
        // than implying an aggregate module-wide growth guarantee.
        for leaf_first in [false, true] {
            let mut module = LlModule::new("aarch64-apple-darwin");
            if leaf_first {
                body(&mut module, "leaf", 650);
            }
            for name in ["left", "right"] {
                caller(&mut module, name, "leaf", 1);
                let index = module.function_count() - 1;
                let function = module.function_mut(index).unwrap();
                function.pre_statepoint_inline = true;
                function.guarded_preinline = true;
            }
            if !leaf_first {
                body(&mut module, "leaf", 650);
            }
            let root = module.define_function("root", DOUBLE, vec![(DOUBLE, "%x".into())]);
            let block = root.create_block("entry");
            for name in ["left", "left", "right", "right"] {
                block.call(DOUBLE, name, &[(DOUBLE, "%x")]);
            }
            block.ret(DOUBLE, "%x");
            let leaf_bytes = module.function_named("leaf").unwrap().estimated_ir_bytes();
            let limit = guarded_specialization_source_small_max_ir_bytes();
            assert!(leaf_bytes > GUARDED_SPECIALIZATION_PREINLINE_MAX_IR_BYTES);
            assert!(leaf_bytes * 4 > limit);
            apply(&mut module);
            let sites = guarded_call_sites(&module);
            for name in ["leaf", "left", "right"] {
                assert!(admitted(&module, name), "{name}");
                assert!(within_growth_budget(
                    &module,
                    module.function_named(name).unwrap(),
                    &sites
                ));
            }
        }
    }

    #[test]
    fn recursive_expansion_is_bounded_without_a_visited_table() {
        let mut module = LlModule::new("aarch64-apple-darwin");
        caller(&mut module, "recursive", "recursive", 1);
        module.function_mut(0).unwrap().pre_statepoint_inline = true;
        module.function_mut(0).unwrap().guarded_preinline = true;
        apply(&mut module);
        assert!(!admitted(&module, "recursive"));
    }

    #[test]
    fn declaration_order_never_reintroduces_large_transitive_copies() {
        for reverse in [false, true] {
            let mut module = LlModule::new("aarch64-apple-darwin");
            if reverse {
                caller(&mut module, "adapter", "large", 1);
                module.function_mut(0).unwrap().pre_statepoint_inline = true;
                module.function_mut(0).unwrap().guarded_preinline = true;
                body(&mut module, "large", 1000);
            } else {
                body(&mut module, "large", 1000);
                caller(&mut module, "adapter", "large", 1);
                module.function_mut(1).unwrap().pre_statepoint_inline = true;
                module.function_mut(1).unwrap().guarded_preinline = true;
            }
            caller(&mut module, "many", "adapter", 4);
            caller(&mut module, "also_large", "large", 4);
            apply(&mut module);
            assert!(!admitted(&module, "large"));
            let sites = guarded_call_sites(&module);
            for function in module.diagnostic_functions() {
                assert!(!guarded(function) || within_growth_budget(&module, function, &sites));
            }
            // The earlier adapter can be conservatively rejected while its
            // large callee was still admitted. The other order may retain
            // the now-small adapter, whose calls remain out of line.
            assert_eq!(admitted(&module, "adapter"), !reverse);
        }
    }

    #[test]
    fn textual_calls_include_invokes_but_not_indirect_global_arguments() {
        assert_eq!(
            raw_callee("%x = invoke double @leaf(double %a) to label %ok unwind label %bad"),
            Some("leaf")
        );
        assert_eq!(
            raw_callee("%x = call double @\"leaf$shape\"(double %a)"),
            Some("leaf$shape")
        );
        assert_eq!(
            raw_callee("%x = call double @leaf(double %a) noinline"),
            None
        );
        assert_eq!(raw_callee("%x = call double %fn(ptr @data)"), None);
    }

    #[test]
    fn independent_numeric_admission_is_preserved_but_its_expansion_is_charged() {
        let mut module = LlModule::new("aarch64-apple-darwin");
        body(&mut module, "numeric", 1000);
        module.function_mut(0).unwrap().guarded_preinline = false;
        caller(&mut module, "guarded_adapter", "numeric", 1);
        let adapter = module.function_mut(1).unwrap();
        adapter.pre_statepoint_inline = true;
        adapter.guarded_preinline = true;
        caller(&mut module, "many", "guarded_adapter", 4);
        caller(&mut module, "also_numeric", "numeric", 4);
        apply(&mut module);
        assert!(admitted(&module, "numeric"));
        assert!(!admitted(&module, "guarded_adapter"));
    }
}
