//! The effect discipline the statepoint rewrite relies on once it runs after
//! the optimizer.
//!
//! rewrite-statepoints-for-gc sees the program only after `default<Os>`, so
//! everything the optimizer may assume about a call has to be true of a call
//! that collects. Three rules carry that, checked here on the IR codegen
//! emits for real programs:
//!
//! 1. A runtime helper's declaration carries a memory attribute (`readnone`,
//!    `readonly`, `memory(...)`) only if the linked table classes the helper
//!    `Leaf`. A collecting call that LLVM believes reads no memory lets it keep
//!    a value loaded from a moved object across the call. The converse does
//!    not hold: a GC leaf is not memory-pure (the store barriers write the
//!    remembered set), so `Leaf` never adds a memory attribute.
//! 2. The root identities (the box into `ptr addrspace(1)` and the launder out
//!    of it, both the empty `"=r,0"` asm) carry no memory attribute: a pure
//!    identity can be merged with an earlier one across a safepoint, handing
//!    the later use the bits read before the collection.
//! 3. A `gc-leaf-function` call to a function this module defines reaches no
//!    collecting call: every call in the callee is itself a leaf (inline asm,
//!    an intrinsic, or marked), or the callee is a `noinline` birth helper
//!    (`perry_birth_*`) called with a non-null raw pointer, which never takes
//!    its allocating arm.
use crate::gc_call_effects::{table_from_rows, GcCallEffect, GcEffects};
use crate::native_root_coverage::{ir_opts, NATIVE_TARGETS};

const MEMORY_ATTRIBUTES: [&str; 6] = [
    "readnone",
    "readonly",
    "writeonly",
    "memory(",
    "argmemonly",
    "inaccessiblememonly",
];

fn memory_attribute(text: &str) -> Option<&'static str> {
    MEMORY_ATTRIBUTES.into_iter().find(|m| text.contains(m))
}

/// Programs whose IR the rules are checked on: births, roots merged at phis,
/// a push loop, a run receiver handle, closures and a `try`.
const CORPUS: [(&str, &str); 3] = [
    (
        "merged_root",
        include_str!("../../../tests/parity/language/class/test_gap_gc_merged_root_relocation.ts"),
    ),
    (
        "push_loop",
        include_str!("../../../tests/parity/language/array/test_gap_gc_derived_push_loop.ts"),
    ),
    (
        "receiver_handle",
        include_str!(
            "../../../tests/parity/language/class/test_gap_gc_receiver_handle_relocation.ts"
        ),
    ),
];

fn corpus_ir(target: &str) -> Vec<(String, String)> {
    let _native = crate::testing::NativeRootsPin::native();
    CORPUS
        .iter()
        .map(|(name, source)| {
            let mut cache = perry_diagnostics::SourceCache::new();
            let file = format!("{name}.ts");
            let parsed = perry_parser::parse_typescript_with_cache(source, &file, &mut cache)
                .unwrap_or_else(|e| panic!("{name}: parse: {e:?}"));
            let module = perry_hir::lower_module(&parsed.module, name, &file)
                .unwrap_or_else(|e| panic!("{name}: lower: {e:?}"));
            let bytes = crate::compile_module(&module, ir_opts(target, true))
                .unwrap_or_else(|e| panic!("{name}: codegen for {target}: {e:#}"));
            (
                format!("{name} [{target}]"),
                String::from_utf8(bytes).unwrap(),
            )
        })
        .collect()
}

#[test]
fn a_memory_contract_holds_only_for_a_gc_leaf() {
    for name in crate::module::memory_contract_helpers() {
        let collecting = table_from_rows(&format!("{name}\tReenters\tno\n"));
        let attrs = crate::module::helper_decl_attrs(&collecting, name);
        assert_eq!(
            memory_attribute(&attrs),
            None,
            "{name}: a collecting helper declared a memory attribute ({attrs:?})"
        );
        let leaf = table_from_rows(&format!("{name}\tLeaf\tno\n"));
        let attrs = crate::module::helper_decl_attrs(&leaf, name);
        assert!(
            memory_attribute(&attrs).is_some(),
            "{name}: the audited contract is lost on a leaf ({attrs:?})"
        );
    }
}

#[test]
fn every_declaration_with_a_memory_attribute_is_a_gc_leaf() {
    let table: &GcEffects = crate::gc_call_effects::test_effects();
    for target in NATIVE_TARGETS {
        for (program, ir) in corpus_ir(target) {
            for line in ir.lines().filter(|l| l.starts_with("declare ")) {
                let Some(memory) = memory_attribute(line.rsplit_once(')').map_or("", |(_, a)| a))
                else {
                    continue;
                };
                let name = line
                    .split_once('@')
                    .and_then(|(_, rest)| rest.split_once('('))
                    .map(|(name, _)| name.trim_matches('"'))
                    .unwrap_or_else(|| panic!("{program}: unreadable declaration {line}"));
                if name.starts_with("llvm.") {
                    continue;
                }
                assert_eq!(
                    table.classify_direct_callee(name),
                    GcCallEffect::CannotCollect,
                    "{program}: `{name}` may collect but is declared `{memory}`: {line}"
                );
            }
        }
    }
}

#[test]
fn root_identities_carry_no_memory_attribute() {
    for target in NATIVE_TARGETS {
        let mut seen = 0usize;
        for (program, ir) in corpus_ir(target) {
            for line in ir.lines() {
                if !(line.contains("asm \"\", \"=r,0\"") && line.contains("addrspace(1)")) {
                    continue;
                }
                seen += 1;
                assert_eq!(memory_attribute(line), None, "{program}: {line}");
                // An attribute group could carry one out of sight.
                assert!(
                    !line.split_whitespace().any(|t| t.starts_with('#')),
                    "{program}: root identity with an attribute group: {line}"
                );
            }
        }
        assert!(seen > 0, "{target}: the corpus has no root identity");
    }
}

/// `(callee, first argument)` of a `call`/`invoke` line, for a direct callee.
fn direct_call(line: &str) -> Option<(&str, &str)> {
    let t = line.trim_start();
    if !(t.contains("call ") || t.contains("invoke ")) || t.contains(" asm ") {
        return None;
    }
    let at = t.find(" @")? + 2;
    let rest = &t[at..];
    let open = rest.find('(')?;
    let callee = rest[..open].trim_matches('"');
    let args = &rest[open + 1..];
    let first = args.split(',').next().unwrap_or("").trim();
    Some((callee, first))
}

fn defined_bodies(ir: &str) -> std::collections::HashMap<&str, (&str, &str)> {
    let mut out = std::collections::HashMap::new();
    for (at, _) in ir.match_indices("\ndefine ") {
        let start = at + 1;
        let header_end = ir[start..].find('\n').map_or(ir.len(), |e| start + e);
        let header = &ir[start..header_end];
        let Some(name) = header
            .split_once(" @")
            .and_then(|(_, rest)| rest.split_once('('))
            .map(|(name, _)| name.trim_matches('"'))
        else {
            continue;
        };
        let end = ir[start..].find("\n}").map_or(ir.len(), |e| start + e);
        out.insert(name, (header, &ir[header_end..end]));
    }
    out
}

fn call_like(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("call ")
        || t.starts_with("tail call ")
        || t.starts_with("invoke ")
        || t.contains(" = call ")
        || t.contains(" = tail call ")
        || t.contains(" = invoke ")
}

fn is_leaf_line(line: &str) -> bool {
    line.contains("\"gc-leaf-function\"")
}

#[test]
fn a_leaf_call_to_a_defined_function_reaches_no_collecting_call() {
    for target in NATIVE_TARGETS {
        let mut leaf_calls = 0usize;
        for (program, ir) in corpus_ir(target) {
            let bodies = defined_bodies(&ir);
            for line in ir.lines().filter(|l| is_leaf_line(l)) {
                let Some((callee, first_arg)) = direct_call(line) else {
                    continue;
                };
                let Some((header, body)) = bodies.get(callee) else {
                    continue;
                };
                leaf_calls += 1;
                let collecting: Vec<&str> = body
                    .lines()
                    .filter(|l| {
                        call_like(l)
                            && !l.contains(" asm ")
                            && !l.contains("@llvm.")
                            && !is_leaf_line(l)
                    })
                    .collect();
                if collecting.is_empty() {
                    continue;
                }
                assert!(
                    callee.starts_with("perry_birth_"),
                    "{program}: leaf call of `{callee}`, which makes collecting calls {collecting:?}\n{line}"
                );
                let groups: Vec<&str> = header
                    .split_whitespace()
                    .filter(|t| t.starts_with('#'))
                    .collect();
                let noinline = header.split_whitespace().any(|t| t == "noinline")
                    || ir.lines().any(|l| {
                        l.strip_prefix("attributes ")
                            .and_then(|rest| rest.split_once(" = "))
                            .is_some_and(|(group, attrs)| {
                                groups.contains(&group)
                                    && attrs.split_whitespace().any(|t| t == "noinline")
                            })
                    });
                assert!(
                    noinline,
                    "{program}: birth helper `{callee}` is not noinline: {header}"
                );
                assert!(
                    first_arg.starts_with("ptr ") && !first_arg.ends_with(" null"),
                    "{program}: leaf birth call without a raw pointer: {line}"
                );
            }
        }
        assert!(
            leaf_calls > 0,
            "{target}: the corpus has no leaf call of a defined function"
        );
    }
}
