//! A hoisted byte proof holds raw addresses that no root keeps alive. That is
//! sound only while (I1) every call that can collect finds the proof dirty and
//! (I2) no address read out of the proof is used after such a call.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

type Set = BTreeSet<String>;

#[derive(Default)]
struct Report {
    violations: Vec<String>,
    proofs: usize,
    calls_after_install: usize,
    address_reads: usize,
}

fn registers(text: &str) -> impl Iterator<Item = String> + '_ {
    text.match_indices('%').map(|(at, _)| {
        text[at..]
            .chars()
            .enumerate()
            .take_while(|(i, c)| *i == 0 || c.is_alphanumeric() || "._-$".contains(*c))
            .map(|(_, c)| c)
            .collect()
    })
}

/// Any call the emitter's own exemptions do not cover. Wider than the call
/// effect table, so a helper reclassified later cannot hide from the check.
fn may_collect(line: &str) -> bool {
    (line.contains("call ") || line.contains("invoke "))
        && ![
            "gc-leaf-function",
            " asm ",
            "@llvm.",
            "@js_shadow_",
            "@js_write_barrier",
        ]
        .iter()
        .any(|exempt| line.contains(exempt))
}

fn function_body<'a>(ir: &'a str, name: &str) -> &'a str {
    ir.split("\ndefine ")
        .find(|f| f.lines().next().unwrap().contains(name) && f.contains("; bytes.hoist.roots "))
        .unwrap_or_else(|| panic!("no {name} body with a hoisted proof:\n{ir}"))
        .split("\n}")
        .next()
        .unwrap()
}

/// Forward may-analysis over one function body to a fixed point.
fn check(body: &str) -> Report {
    let mut report = Report::default();
    let (mut states, mut addresses) = (Set::new(), Set::new());
    for marker in body.lines().filter(|l| l.contains("; bytes.hoist.roots ")) {
        let field = |name: &str| {
            let value = marker.split(name).nth(1).unwrap();
            format!("%{}", value.split_whitespace().next().unwrap())
        };
        states.insert(field(" state="));
        addresses.extend([field(" data="), field(" owner_raw=")]);
        report.proofs += 1;
    }
    let mut blocks: Vec<(String, Vec<&str>)> = vec![];
    for line in body.lines().skip(1).map(str::trim) {
        match line.strip_suffix(':') {
            Some(label) => blocks.push((label.to_owned(), vec![])),
            None if !line.is_empty() => blocks.last_mut().unwrap().1.push(line),
            None => {}
        }
    }
    let define = |line: &str| -> Option<(String, String)> {
        let (reg, rhs) = line.split_once(" = ")?;
        reg.starts_with('%')
            .then(|| (reg.to_owned(), rhs.to_owned()))
    };
    // Every value computed from an address, without following memory.
    let mut derived = Set::new();
    loop {
        let before = derived.len();
        for (reg, rhs) in blocks.iter().flat_map(|b| &b.1).filter_map(|l| define(l)) {
            let from = match rhs.split(' ').next().unwrap() {
                "load" => &addresses,
                "add" | "sub" | "or" | "and" | "inttoptr" | "ptrtoint" | "phi" | "bitcast"
                | "select" | "getelementptr" => &derived,
                _ => continue,
            };
            if registers(&rhs).any(|r| from.contains(&r)) {
                derived.insert(reg);
            }
        }
        if derived.len() == before {
            break;
        }
    }
    report.address_reads = derived.len();

    let index: BTreeMap<&str, usize> = blocks
        .iter()
        .enumerate()
        .map(|(i, (label, _))| (label.as_str(), i))
        .collect();
    // Per block: the proofs that may be clean and the values that may be stale.
    let mut entry: Vec<Option<(Set, Set)>> = vec![None; blocks.len()];
    entry[0] = Some(Default::default());
    let mut work = vec![0];
    let mut violations = Set::new();
    while let Some(at) = work.pop() {
        let (label, lines) = &blocks[at];
        let (mut clean, mut stale) = entry[at].clone().unwrap();
        for line in lines.iter().filter(|l| !l.starts_with(';')) {
            let defined = define(line);
            let rhs = defined.as_ref().map_or(*line, |(_, rhs)| rhs);
            if !rhs.starts_with("phi") && registers(rhs).any(|r| stale.contains(&r)) {
                violations.insert(format!("I2 {label}: {line}"));
            }
            if may_collect(line) {
                report.calls_after_install += 1;
                violations.extend(clean.iter().map(|s| format!("I1 {label}: {s} at {line}")));
                stale.extend(derived.iter().cloned());
            }
            if let Some((value, slot)) = line
                .strip_prefix("store i8 ")
                .and_then(|rest| rest.split_once(", ptr "))
            {
                if states.contains(slot) && value == "0" {
                    clean.remove(slot);
                } else if states.contains(slot) {
                    clean.insert(slot.to_owned());
                }
            }
            // A phi takes its state from the edge that entered the block.
            if let Some((reg, _)) = defined.filter(|(_, rhs)| !rhs.starts_with("phi")) {
                stale.remove(&reg);
            }
        }
        let targets = lines
            .iter()
            .flat_map(|l| l.split("label %").skip(1))
            .filter_map(|t| index.get(t.split([',', ' ', ']']).next().unwrap()));
        for &next in targets {
            let leaving = &stale;
            let mut stale = leaving.clone();
            let edge = format!(", %{label} ]");
            for (reg, rhs) in blocks[next].1.iter().filter_map(|l| define(l)) {
                let Some(phi) = rhs.strip_prefix("phi ") else {
                    continue;
                };
                let incoming = phi.split('[').find(|arm| arm.contains(&edge));
                if incoming.is_some_and(|arm| {
                    registers(arm.split(',').next().unwrap()).any(|r| leaving.contains(&r))
                }) {
                    stale.insert(reg);
                } else {
                    stale.remove(&reg);
                }
            }
            let seen = entry[next].get_or_insert_with(|| {
                work.push(next);
                Default::default()
            });
            let before = (seen.0.len(), seen.1.len());
            seen.0.extend(clean.iter().cloned());
            seen.1.extend(stale);
            if before != (seen.0.len(), seen.1.len()) {
                work.push(next);
            }
        }
    }
    report.violations = violations.into_iter().collect();
    report
}

fn method(receiver: u32, name: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::LocalGet(receiver)),
            property: name.into(),
            byte_offset: 0,
        }),
        args,
        type_args: vec![],
        byte_offset: 0,
        callee_text: None,
    }
}

/// One loop per access kind, each with a callback between two accesses.
fn witnesses() -> Vec<(&'static str, String)> {
    let index = || Box::new(Expr::LocalGet(3));
    let bytes = || Box::new(Expr::LocalGet(1));
    let read = || Expr::Uint8ArrayGet {
        element_offset: 0,
        array: bytes(),
        index: index(),
    };
    let write = || Expr::Uint8ArraySet {
        element_offset: 0,
        array: bytes(),
        index: index(),
        value: Box::new(Expr::Integer(19)),
    };
    let element = || Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: bytes(),
        index: index(),
    };
    let u32_at = || method(1, "readUInt32LE", vec![Expr::LocalGet(3)]);
    let get_u16 = || method(1, "getUint16", vec![Expr::LocalGet(3), Expr::Bool(true)]);
    let set_u16 = || method(1, "setUint16", vec![Expr::LocalGet(3), Expr::Integer(7)]);
    let cases: Vec<(&'static str, &str, Vec<Expr>)> = vec![
        (
            "u8 read and write",
            "Uint8Array",
            vec![read(), write(), read()],
        ),
        ("f64 read", "Float64Array", vec![element(), element()]),
        ("i32 read", "Int32Array", vec![element(), element()]),
        ("buffer method", "Buffer", vec![read(), u32_at(), u32_at()]),
        (
            "dataview",
            "DataView",
            vec![get_u16(), set_u16(), get_u16()],
        ),
    ];
    cases
        .into_iter()
        .map(|(name, class, accesses)| {
            let body = accesses
                .into_iter()
                .flat_map(|access| [Stmt::Expr(access), call_callback()])
                .collect();
            let params = vec![
                param(2, Type::Any),
                param(3, Type::Number),
                param(1, Type::Named(class.into())),
            ];
            let mut module = Module::new("call_edge.ts");
            // Two loops: the calls of the second see the first one's proof.
            let first = loop_body(body);
            module.functions.push(function(
                vec![first.clone(), call_callback(), first],
                params,
            ));
            (name, ir(module))
        })
        .collect()
}

#[test]
fn no_hoisted_address_is_used_after_a_collecting_call() {
    crate::temp_root_coverage::under_both_lowerings(|mode| {
        for (name, ir) in witnesses() {
            let report = check(function_body(&ir, "witness"));
            assert!(
                report.proofs > 0 && report.calls_after_install > 1 && report.address_reads > 1,
                "{mode}/{name}: the witness must read through a proof around calls"
            );
            assert_eq!(report.violations, Vec::<String>::new(), "{mode}/{name}");
        }
    });
}

#[test]
fn the_call_edge_check_detects_both_planted_violations() {
    for (name, ir) in witnesses() {
        let body = function_body(&ir, "witness");
        let (mut undirtied, mut planted) = (body.to_owned(), body.to_owned());
        for marker in body.lines().filter(|l| l.contains("; bytes.hoist.roots ")) {
            let slot = |field: &str| {
                let value = marker.split(field).nth(1).unwrap();
                value.split_whitespace().next().unwrap()
            };
            let dirty = format!("  store i8 0, ptr %{}\n", slot(" state="));
            undirtied = undirtied.replace(&dirty, "");
            let address = format!(" = load i64, ptr %{}\n", slot(" data="));
            let call = format!("{address}  call void @planted_collect()\n");
            planted = planted.replace(&address, &call);
        }
        let undirtied = check(&undirtied).violations;
        assert!(
            undirtied.iter().any(|v| v.starts_with("I1")),
            "{name}: a call that leaves the proof clean must be detected"
        );
        let stale = check(&planted).violations;
        assert!(
            stale.iter().any(|v| v.starts_with("I2")),
            "{name}: an address held across a call must be detected"
        );
    }
}

#[test]
fn the_call_edge_check_follows_an_address_through_a_phi() {
    let held = "define void @held() {
entry:
  ; bytes.hoist.roots receiver=r owner_raw=o data=d state=s
  %old = load i64, ptr %d
  call void @planted_collect()
  br label %next
next:
  %p = phi i64 [ %old, %entry ]
  %q = inttoptr i64 %p to ptr
  ret void";
    assert_eq!(
        check(held).violations,
        ["I2 next: %q = inttoptr i64 %p to ptr"]
    );
    let reloaded = "define void @reloaded() {
entry:
  ; bytes.hoist.roots receiver=r owner_raw=o data=d state=s
  %a = load i64, ptr %d
  br label %loop
loop:
  %p = phi i64 [ %a, %entry ], [ %b, %loop ]
  %q = inttoptr i64 %p to ptr
  call void @planted_collect()
  %b = load i64, ptr %d
  br label %loop";
    assert_eq!(check(reloaded).violations, Vec::<String>::new());
}

/// The dirty store is the proof's whole cost at a call. A lifetime use would
/// grow the IR with proofs times calls, across the whole function.
#[test]
fn a_hoisted_proof_adds_no_lifetime_use_after_a_call() {
    crate::temp_root_coverage::under_both_lowerings(|mode| {
        for (name, ir) in witnesses() {
            let uses = function_body(&ir, "witness")
                .lines()
                .filter(|l| l.contains("asm sideeffect \"\", \"r"))
                .count();
            assert_eq!(uses, 0, "{mode}/{name}");
        }
    });
}
