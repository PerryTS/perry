//! Derived GC pointers after the statepoint rewrite, for the two fixtures of
//! the late statepoint rewrite.
//!
//! A relocation names a base and a derived value; the shipped map records a
//! derived slot whenever the two are different values, and the walker rewrites
//! it as `new_base + (derived - base)` when the base moves. The offset is a run
//! time quantity, so what can be held statically is where a nonzero one can
//! come from: arithmetic on a `ptr addrspace(1)` (a `getelementptr`). A
//! derived value without such arithmetic in its definition is a phi or select
//! of references whose base is the matching phi or select of their bases
//! (`x` and `x.base`): its offset is 0. Perry's only emitter of
//! `ptr addrspace(1)` arithmetic is the run receiver handle of
//! `class_guard_memo` (`receiver - bias`). So:
//!
//! * the GC owner's push loop (`f` reads `a[i]` around `out.push`) has no
//!   managed arithmetic after the rewrite, so every derived entry of its map
//!   has offset 0. A pass that hoisted an element address out of the loop as a
//!   managed pointer would add one and fail here;
//! * the run receiver (`sum`) does carry its handle across a safepoint as a
//!   derived value with a nonzero offset, the end-to-end case the runtime
//!   fixture (`crates/perry/tests/gc_derived_pointer_fixtures.rs`) moves.
//!
//! Both are read from the module the production pipeline hands the backend
//! (`inprocess::rewritten_ir_for_tests`, `-Os`, native roots).
use super::NATIVE_TARGETS;

fn rewritten_ir(name: &str, source: &str, target: &str) -> String {
    let mut cache = perry_diagnostics::SourceCache::new();
    let file = format!("{name}.ts");
    let parsed = perry_parser::parse_typescript_with_cache(source, &file, &mut cache)
        .unwrap_or_else(|e| panic!("{name}: parse: {e:?}"));
    let module = perry_hir::lower_module(&parsed.module, name, &file)
        .unwrap_or_else(|e| panic!("{name}: lower: {e:?}"));
    let ir = super::native_ir(&module, target, true);
    let _native = crate::testing::NativeRootsPin::native();
    crate::inprocess::rewritten_ir_for_tests(&ir, target, "-Os")
        .unwrap_or_else(|e| panic!("{name}: pipeline failed for {target}: {e:#}"))
}

/// The bodies of the functions whose symbol names the user function
/// `function` (its body and its typed twin).
fn bodies<'a>(ir: &'a str, function: &str) -> Vec<&'a str> {
    let suffixes = [format!("__{function}("), format!("__{function}$sig\"(")];
    ir.match_indices("\ndefine ")
        .filter_map(|(at, _)| {
            let start = at + 1;
            let header_end = ir[start..].find('\n').map_or(ir.len(), |e| start + e);
            let header = &ir[start..header_end];
            suffixes
                .iter()
                .any(|s| header.contains(s.as_str()))
                .then(|| &ir[start..ir[start..].find("\n}").map_or(ir.len(), |e| start + e)])
        })
        .collect()
}

/// `(base, derived)` of every relocation in `body`, from the printer's
/// `; (%base, %derived)` comment.
fn relocations(body: &str) -> Vec<(&str, &str)> {
    body.lines()
        .filter(|l| l.contains("@llvm.experimental.gc.relocate"))
        .filter_map(|l| {
            let (_, pair) = l.rsplit_once("; (")?;
            let (base, derived) = pair.trim_end_matches(')').split_once(", ")?;
            Some((base.trim(), derived.trim()))
        })
        .collect()
}

fn managed_arithmetic(body: &str) -> Vec<&str> {
    body.lines()
        .filter(|l| {
            l.trim_start()
                .split_once(" = getelementptr ")
                .is_some_and(|(_, rest)| rest.contains(", ptr addrspace(1) %"))
        })
        .collect()
}

#[test]
fn the_push_loop_has_only_offset_zero_derived_pointers() {
    let source =
        include_str!("../../../../tests/parity/language/array/test_gap_gc_derived_push_loop.ts");
    for target in NATIVE_TARGETS {
        let ir = rewritten_ir("push_loop", source, target);
        let f = bodies(&ir, "f");
        assert!(!f.is_empty(), "{target}: no function `f`");
        let relocated: usize = f.iter().map(|b| relocations(b).len()).sum();
        assert!(relocated > 0, "{target}: `f` relocates nothing; no subject");
        for body in &f {
            let arithmetic = managed_arithmetic(body);
            assert!(
                arithmetic.is_empty(),
                "{target}: `f` computes a managed address (a derived pointer with a \
                 nonzero offset): {arithmetic:#?}"
            );
        }
    }
}

#[test]
fn the_run_receiver_handle_is_a_nonzero_offset_derived_pointer() {
    let source = include_str!(
        "../../../../tests/parity/language/class/test_gap_gc_receiver_handle_relocation.ts"
    );
    for target in NATIVE_TARGETS {
        let ir = rewritten_ir("receiver_handle", source, target);
        let sum = bodies(&ir, "sum");
        assert!(!sum.is_empty(), "{target}: no function `sum`");
        let handle = sum.iter().any(|body| !managed_arithmetic(body).is_empty());
        assert!(
            handle,
            "{target}: `sum` has no run receiver handle; no subject"
        );
        let derived: Vec<(&str, &str)> = sum
            .iter()
            .flat_map(|b| relocations(b))
            .filter(|(base, derived)| base != derived)
            .collect();
        assert!(
            !derived.is_empty(),
            "{target}: the run receiver handle of `sum` is not relocated as a derived \
             pointer of its receiver:\n{}",
            sum.join("\n")
        );
    }
}
