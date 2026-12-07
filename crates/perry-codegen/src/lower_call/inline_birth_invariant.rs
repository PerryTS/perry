//! Whole-module inline-birth invariant. Births are plain bump allocations: the
//! header is a constant packed word, nothing reads a runtime colour cell and
//! nothing calls back into the collector after the slots are written.
use std::collections::{BTreeMap, BTreeSet};

fn store_target(line: &str) -> Option<&str> {
    line.strip_prefix("store ")?
        .split_once(", ptr ")
        .map(|(_, target)| target.split(',').next().unwrap().trim())
}

fn registers(text: &str) -> Vec<String> {
    text.split('%')
        .skip(1)
        .map(|s| {
            format!(
                "%{}",
                s.chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                    .collect::<String>()
            )
        })
        .collect()
}

fn dependencies(value: &str, defs: &BTreeMap<String, String>, seen: &mut BTreeSet<String>) {
    if !seen.insert(value.to_string()) {
        return;
    }
    if let Some(rhs) = defs.get(value) {
        for child in registers(rhs) {
            dependencies(&child, defs, seen);
        }
    }
}

pub(super) fn check(ir: &str) {
    let mut sites = 0;
    let mut arrays = 0;
    let mut objects = 0;
    assert!(
        !ir.contains("js_gc_note_black_birth"),
        "births carry no black-birth seed call"
    );
    for function in ir.split("\ndefine ").skip(1) {
        let lines: Vec<_> = function
            .split_once("\n}")
            .unwrap()
            .0
            .lines()
            .map(str::trim)
            .collect();
        let defs: BTreeMap<_, _> = lines
            .iter()
            .filter_map(|line| line.split_once(" = "))
            .map(|(lhs, rhs)| (lhs.to_string(), rhs.to_string()))
            .collect();
        if function
            .lines()
            .next()
            .unwrap()
            .contains("@perry_birth_class(")
        {
            super::shared_birth_invariant::check(function);
            objects += 1;
            continue;
        }
        for slow in lines.iter().filter(|l| l.contains(super::INLINE_SLOW_CALL)) {
            sites += 1;
            let slow_reg = slow.split_once(" = ").unwrap().0;
            let (raw, _) = defs
                .iter()
                .find(|(_, rhs)| {
                    rhs.starts_with("phi ptr ") && registers(rhs).iter().any(|r| r == slow_reg)
                })
                .expect("raw fast/slow merge");
            let (_, header) = lines
                .iter()
                .enumerate()
                .find(|(_, l)| store_target(l) == Some(raw.as_str()))
                .expect("each raw allocation must write a header");
            if header.starts_with("store <2 x i64>") {
                objects += 1;
            } else {
                arrays += 1;
            }
            if let Some(operand) = registers(header).into_iter().next() {
                let mut deps = BTreeSet::new();
                dependencies(&operand, &defs, &mut deps);
                assert!(
                    !deps
                        .iter()
                        .filter_map(|r| defs.get(r))
                        .any(|rhs| rhs.starts_with("load volatile i8")),
                    "the header must not depend on a runtime birth colour load"
                );
            }
        }
    }
    assert!(
        arrays >= 3 && objects > 0,
        "both independent inline allocators must be live"
    );
    assert!(sites > 0, "inline slow sites must be live");
    assert!(
        !ir.contains("call void @js_write_barrier_root_heap_word("),
        "no per-site root-shading workaround"
    );
}
