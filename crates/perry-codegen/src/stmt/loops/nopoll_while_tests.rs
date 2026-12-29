//! R-LOOP-NOPOLL-WHILE, R-LOOP-BISECT, R-LOOP-NOPOLL-STRIDE, R-NOPOLL-DECLARED,
//! R-TA-INT-CMP-BRANCH and the i32-slot compare, on the IR of source functions
//! with declared typed-array parameters (no facts). Each off switch is checked
//! by rerunning the test it guards in a child process, where it must fail.
use crate::{CompileOptions, compile_module};
use perry_hir::Module;

fn hir(source: &str) -> Module {
    let ast = perry_parser::parse_typescript(source, "whilecopy.ts").unwrap();
    perry_hir::lower_module(&ast, "whilecopy", "whilecopy.ts").unwrap()
}

fn ir(source: &str) -> String {
    let opts: CompileOptions = crate::expr::class_field_barrier_tests::ir_opts();
    String::from_utf8(compile_module(&hir(source), opts).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

/// The body of the `$sig` (else `$generic`, else plain) definition of the source function `name`.
fn func<'a>(ir: &'a str, name: &str) -> &'a str {
    let at = ["$sig(", "$generic(", "("]
        .iter()
        .map(|s| format!("@perry_fn_whilecopy__{name}{s}"))
        .find_map(|head| {
            ir.match_indices("\ndefine ")
                .map(|(i, _)| i + 1)
                .find(|&i| ir[i..].lines().next().is_some_and(|l| l.contains(&head)))
        })
        .unwrap_or_else(|| {
            let defs: Vec<&str> = ir.lines().filter(|l| l.starts_with("define ")).collect();
            panic!("no definition of {name}:\n{}", defs.join("\n"))
        });
    let end = ir[at..].find("\n}\n").map_or(ir.len(), |e| at + e + 3);
    &ir[at..end]
}

/// Labels defined in `f` that start with `prefix.` followed by a number.
fn labels(f: &str, prefix: &str) -> usize {
    f.lines()
        .filter(|l| {
            l.strip_prefix(prefix)
                .and_then(|r| r.strip_prefix('.'))
                .and_then(|r| r.strip_suffix(':'))
                .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))
        })
        .count()
}

/// The lines of the block `label` (without its label line).
fn block<'a>(f: &'a str, label: &str) -> Vec<&'a str> {
    f.lines()
        .skip_while(|l| *l != format!("{label}:"))
        .skip(1)
        .take_while(|l| !l.is_empty() && !l.ends_with(':'))
        .collect()
}

fn block_labels<'a>(f: &'a str, prefix: &str) -> Vec<&'a str> {
    f.lines()
        .filter_map(|l| l.strip_suffix(':'))
        .filter(|l| l.starts_with(&format!("{prefix}.")))
        .collect()
}

fn rerun_with(test: &str, var: &str, value: &str) {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("stmt::loops::nopoll_clone::while_tests::{test}"),
            "--nocapture",
        ])
        .env(var, value)
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&child.stdout).contains("running 1 test"),
        "the rerun did not find {test}"
    );
    assert!(
        !child.status.success(),
        "{test} must fail under {var}={value}"
    );
}

const BISECT: &str = r#"
export function bisect(u: Uint32Array, key: number): number {
  let lo = 0, hi = u.length;
  while (lo < hi) { const m = (lo + hi) >>> 1; if (u[m] < key) lo = m + 1; else hi = m; }
  return lo;
}
"#;

/// A bisection over a fixed window whose key has an integer range.
const WINDOW: &str = r#"
export function window(u: Uint32Array, x: number): number {
  const b = ((x >>> 8) & 255) << 12, k = (x >>> 16) & 4095;
  let lo = 0, hi = 4096;
  while (lo < hi) { const m = (lo + hi) >>> 1; if (u[b + m] < k) lo = (m + 1) | 0; else hi = m; }
  return lo;
}
console.log(window(new Uint32Array(1 << 20), 5));
"#;

const SCAN: &str = r#"
export function scan(u: Uint32Array, key: number): number {
  let i = 0;
  while (i < u.length && u[i] !== key) i++;
  return i;
}
"#;

/// A bisection over a declared typed array runs in a call-free copy behind
/// its entry test (`nopoll.bisect`): no poll, no stride count. The ordinary
/// loop keeps its poll.
#[test]
fn a_bisection_runs_in_a_call_free_copy_behind_its_entry_test() {
    // Loop polls exist only in the shadow lowering.
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let ir = ir(BISECT);
    let f = func(&ir, "bisect");
    assert_eq!(labels(f, "nopoll.fast"), 1, "a copy:\n{f}");
    assert_eq!(labels(f, "nopoll.bisect"), 1, "the entry test:\n{f}");
    assert_eq!(labels(f, "nopoll.stride.check"), 0, "no stride count:\n{f}");
    assert_eq!(
        f.matches("call void @js_gc_loop_safepoint(").count(),
        1,
        "only the ordinary loop polls:\n{f}"
    );
    // The entry test: both bounds are exact non-negative int32s.
    let test = block(f, block_labels(f, "nopoll.fast")[0]);
    assert!(
        test.iter()
            .filter(|l| l.contains("fcmp oeq double"))
            .count()
            == 2
            && test.iter().filter(|l| l.contains("icmp sge i32")).count() == 2,
        "lo and hi are tested at entry:\n{}",
        test.join("\n")
    );
}

#[test]
fn while_copy_off_switch() {
    rerun_with(
        "a_bisection_runs_in_a_call_free_copy_behind_its_entry_test",
        "PERRY_LOOP_NOPOLL_WHILE",
        "0",
    );
}

/// A `while` with no trip bound counts its stride: every cycle of the copy
/// passes a block that counts down and, once per stride, a cold block that
/// tests the arming word and leaves for the ordinary loop.
#[test]
fn an_unbounded_while_copy_counts_its_stride() {
    // Loop polls exist only in the shadow lowering.
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let ir = ir(SCAN);
    let f = func(&ir, "scan");
    assert_eq!(labels(f, "nopoll.fast"), 1, "a copy:\n{f}");
    assert_eq!(labels(f, "nopoll.bisect"), 0, "not a bisection:\n{f}");
    let checks = block_labels(f, "nopoll.stride.check");
    assert_eq!(checks.len(), 1, "one stride check:\n{f}");
    let check = block(f, checks[0]);
    let generic = block_labels(f, "nopoll.generic")[0];
    assert!(
        check
            .iter()
            .any(|l| l.contains("load volatile i32, ptr @PERRY_GC_POLL_ARMED"))
            && check
                .iter()
                .any(|l| l.contains("br i1") && l.contains(&format!("label %{generic}"))),
        "the check reads the arming word and may leave for the ordinary loop:\n{}",
        check.join("\n")
    );
    assert!(
        check.iter().any(|l| l.contains("store i32 65536,")),
        "the check reloads the stride:\n{}",
        check.join("\n")
    );
}

/// A scan target has no poll to remove, so a loop that reads no plain Array
/// is lowered once: typed-array `while` and `for` loops, which all get a copy
/// on a polling target (the control).
#[test]
fn a_loop_without_an_array_binding_has_no_copy_on_a_scan_target() {
    const FOR: &str = r#"
export function mix(u: Uint8Array, n: number, z: any): any {
  let h: any = z;
  for (let i = 0; i < n; i++) { const b = u[i]; h = (h ^ b) + 1; }
  return h;
}
"#;
    for (source, name) in [(BISECT, "bisect"), (SCAN, "scan"), (FOR, "mix")] {
        let copies = |ir: &str| ir.matches("\nnopoll.").count();
        {
            let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
            let ir = ir(source);
            let f = func(&ir, name);
            assert!(copies(f) > 0, "control: a copy where loops poll:\n{f}");
        }
        let _scan = crate::codegen::helpers::NativeRootsPin::scan();
        let ir = ir(source);
        let f = func(&ir, name);
        assert_eq!(copies(f), 0, "{name} is lowered once:\n{f}");
    }
}

/// Near misses of the bisection shape keep the stride count: `hi = m - 1`
/// (an inclusive search), a `continue` that writes neither bound, and a
/// midpoint that is not `(lo + hi) >>> 1`.
#[test]
fn only_the_bisection_shape_drops_the_stride() {
    // Loop polls exist only in the shadow lowering.
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let ir = ir(r#"
export function inclusive(u: Uint32Array, key: number): number {
  let lo = 0, hi = u.length;
  while (lo < hi) { const m = (lo + hi) >>> 1; if (u[m] < key) lo = m + 1; else hi = m - 1; }
  return lo;
}
export function skips(u: Uint32Array, key: number): number {
  let lo = 0, hi = u.length;
  while (lo < hi) { const m = (lo + hi) >>> 1; if (u[m] === 7) continue; if (u[m] < key) lo = m + 1; else hi = m; }
  return lo;
}
export function third(u: Uint32Array, key: number): number {
  let lo = 0, hi = u.length;
  while (lo < hi) { const m = (lo + hi + hi) >>> 1; if (u[m] < key) lo = m + 1; else hi = m; }
  return lo;
}
"#);
    for name in ["inclusive", "third"] {
        let f = func(&ir, name);
        assert_eq!(labels(f, "nopoll.bisect"), 0, "{name}:\n{f}");
        assert_eq!(labels(f, "nopoll.stride.check"), 1, "{name}:\n{f}");
    }
    // Two statements after the first write: the copy does not apply.
    let f = func(&ir, "skips");
    assert_eq!(labels(f, "nopoll.bisect"), 0, "skips:\n{f}");
}

#[test]
fn bisection_bound_off_switch() {
    rerun_with(
        "a_bisection_runs_in_a_call_free_copy_behind_its_entry_test",
        "PERRY_LOOP_BISECT_BOUND",
        "0",
    );
}

/// `lo < hi` over two i32 slots is one `icmp slt i32` (no `sitofp` pair for
/// LLVM to fold, which it cannot once it proves one side non-negative).
#[test]
fn two_i32_slots_compare_as_i32() {
    let ir = ir(WINDOW);
    let f = func(&ir, "window");
    for cond in block_labels(f, "while.cond") {
        let b = block(f, cond);
        assert!(
            b.iter().any(|l| l.contains("icmp slt i32"))
                && !b.iter().any(|l| l.contains("fcmp olt double")),
            "{cond}:\n{}",
            b.join("\n")
        );
    }
}

#[test]
fn i32_slot_compare_off_switch() {
    rerun_with(
        "two_i32_slots_compare_as_i32",
        "PERRY_I32_SLOT_COMPARE",
        "0",
    );
}

const IF_CMP: &str = r#"
export function pick(u: Uint32Array, i: number, x: number): number {
  const k = (x >>> 4) & 255;
  if (u[i] < k) return 1;
  return 2;
}
"#;

/// R-TA-INT-CMP-BRANCH: an `if` over an integer element compare branches from
/// both arms; no `i1` join of the two bits.
#[test]
fn an_if_over_an_element_compare_branches_from_both_arms() {
    let ir = ir(IF_CMP);
    let f = func(&ir, "pick");
    assert_eq!(labels(f, "tael.icmp.slow"), 1, "the rule applies:\n{f}");
    assert_eq!(labels(f, "tael.icmp.done"), 0, "no join:\n{f}");
    let then = block_labels(f, "if.then")[0];
    let els = block_labels(f, "if.else")[0];
    let to_both = f
        .lines()
        .filter(|l| {
            let l = l.trim();
            l.starts_with("br i1 ")
                && l.contains(&format!("label %{then},"))
                && l.ends_with(&format!("label %{els}"))
        })
        .count();
    assert_eq!(to_both, 2, "both arms branch to then/else:\n{f}");
}

#[test]
fn int_cmp_branch_off_switch() {
    rerun_with(
        "an_if_over_an_element_compare_branches_from_both_arms",
        "PERRY_INT_CMP_BRANCH",
        "0",
    );
}

const SCAN_CMP: &str = r#"
export function below(u: Uint32Array, x: number): number {
  const k = x & 255;
  let i = 0;
  while (i < 100000) { if (u[i] < k) break; i = i + 1; }
  return i;
}
"#;

/// R-NOPOLL-DECLARED: in a strided `while` copy, the element compare of a
/// declared receiver reads the receiver the copy admitted at its entry: of
/// the two copies' compares, only the ordinary loop's admits the receiver
/// per access (its proof-state test, `bytes.access.check`), plus each
/// compare's slow arm.
#[test]
fn a_strided_copy_compares_through_its_hoisted_receiver() {
    // Loop polls exist only in the shadow lowering.
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let ir = ir(SCAN_CMP);
    let f = func(&ir, "below");
    assert_eq!(labels(f, "nopoll.stride.check"), 1, "strided copy:\n{f}");
    assert_eq!(
        labels(f, "bytes.access.check"),
        3,
        "per-access admission only outside the copy's inline arm:\n{f}"
    );
}

#[test]
fn nopoll_declared_off_switch() {
    rerun_with(
        "a_strided_copy_compares_through_its_hoisted_receiver",
        "PERRY_NOPOLL_DECLARED",
        "0",
    );
}

/// R-NOPOLL-PRIVATE: a tier inside the call-free copy that holds `h` in
/// private storage (`number_local_loop`) leaves for the ordinary loop only
/// through the block that writes `h` back; leaving directly resumed the loop
/// with the value `h` had at entry.
#[test]
fn a_private_clone_leaves_the_copy_through_its_write_back() {
    // Loop polls exist only in the shadow lowering.
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let ir = ir(r#"
export function hash(u: Uint8Array, n: number, z: any, key: any): any {
  let h: any = z;
  for (let i = 0; i < n; i++) h = (u[i] > 5 && u[i] == key) ? (h ^ 1) : (h + 3);
  return h;
}
"#);
    let f = func(&ir, "hash");
    assert_eq!(labels(f, "nopoll.fast"), 1, "a copy:\n{f}");
    let leaves = block_labels(f, "nopoll.leave");
    assert_eq!(leaves.len(), 1, "one write-back block:\n{f}");
    let leave = block(f, leaves[0]);
    let generic = block_labels(f, "nopoll.generic")[0];
    assert!(
        leave.iter().any(|l| l.trim().starts_with("store "))
            && leave
                .last()
                .is_some_and(|l| l.contains(&format!("br label %{generic}"))),
        "it writes the private value back, then enters the ordinary loop:\n{}",
        leave.join("\n")
    );
    // The copy's clone: its blocks lie between its loop head and the head of
    // the plain loop lowered beside it, which reads the ordinary slots.
    let index = |label: &str| -> usize { label.rsplit('.').next().unwrap().parse().unwrap() };
    let last = |prefix: &str| index(block_labels(f, prefix).last().unwrap());
    let clone = last("for.number_locals_fast.cond")..last("for.number_locals_slow.cond");
    let edges_into = |target: &str| -> usize {
        f.lines()
            .filter_map(|l| l.strip_suffix(':'))
            .filter(|l| *l != "entry.0" && clone.contains(&index(l)))
            .filter(|l| {
                block(f, l).iter().any(|i| {
                    i.split("label %")
                        .skip(1)
                        .any(|t| t == target || t.starts_with(&format!("{target},")))
                })
            })
            .count()
    };
    assert!(
        edges_into(leaves[0]) > 0,
        "the clone leaves through it:\n{f}"
    );
    assert_eq!(
        edges_into(generic) - usize::from(clone.contains(&index(leaves[0]))),
        0,
        "no other block of the clone enters the ordinary loop:\n{f}"
    );
}

/// A `const b = u[i]` lowered again in the copy stores its int32 shadow as an
/// assignment does. The read may be `undefined`, whose `fptosi` is poison:
/// the shadow takes ToInt32 of it.
#[test]
fn an_element_shadow_is_not_an_unguarded_conversion_of_undefined() {
    // The copy exists where the ordinary loop polls: a shadow-stack target.
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let ir = ir(r#"
export function mix(u: Uint8Array, n: number, z: any): any {
  let h: any = z;
  for (let i = 0; i < n; i++) { const b = u[i]; h = (h ^ b) + 1; }
  return h;
}
"#);
    let f = func(&ir, "mix");
    assert_eq!(labels(f, "nopoll.fast"), 1, "a copy:\n{f}");
    let mut maybe_undefined = 0;
    for label in f.lines().filter_map(|l| l.strip_suffix(':')) {
        let b = block(f, label);
        for phi in b
            .iter()
            .filter(|l| l.contains("phi double") && l.contains("0x7FFC000000000001"))
        {
            maybe_undefined += 1;
            let value = phi.trim().split(' ').next().unwrap();
            assert!(
                !b.iter()
                    .any(|l| l.contains(&format!("fptosi double {value} to"))),
                "{label} converts a value that may be undefined:\n{}",
                b.join("\n")
            );
        }
    }
    assert!(maybe_undefined > 0, "the read's miss is a value here:\n{f}");
}

/// R-NOPOLL-RESUME (#17397): inside the call-free copy the int32 counter copy
/// (`i32_counter`) holds `i` only in its i32 slot. A cut leaves through the
/// block that writes it back, and the ordinary loop seeds its own counter
/// from that slot, not from the init's literal (which restarted the loop).
#[test]
fn the_counter_copy_resumes_the_ordinary_loop_where_it_left() {
    // Loop polls exist only in the shadow lowering.
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let ir = ir(r#"
export function flip(b: Uint8Array, n: number): number {
  let a = 225;
  for (let i = 0; i < n; i++) {
    if (b[a] === 1) a = 1;
    else a = (4294967295 - a) >>> 0;
  }
  return a;
}
"#);
    let f = func(&ir, "flip");
    assert_eq!(labels(f, "nopoll.fast"), 1, "a copy:\n{f}");
    let generic = block_labels(f, "nopoll.generic")[0];
    let index = |label: &str| -> usize { label.rsplit('.').next().unwrap().parse().unwrap() };
    let last = |prefix: &str| index(block_labels(f, prefix).last().unwrap());
    let clone = last("for.iv.fast.cond")..last("for.iv.slow.cond");
    let leave = *block_labels(f, "nopoll.leave")
        .iter()
        .find(|l| clone.contains(&index(l)))
        .unwrap_or_else(|| panic!("no write-back block in the counter copy:\n{f}"));
    let lines = block(f, leave);
    let range = block_labels(f, "for.iv.counter_i32.range");
    assert_eq!(
        range.len(),
        1,
        "the ordinary loop seeds its counter from the slot; the copy from the literal:\n{f}"
    );
    // The slot the ordinary loop reads `i` from, not the one of `a`.
    let slot = block(f, range[0])
        .iter()
        .find_map(|l| l.split_once("load double, ptr ")?.1.split(',').next())
        .unwrap_or_else(|| panic!("no counter load:\n{f}"));
    let writes_counter = lines.iter().any(|l| {
        let store = l.trim().strip_prefix("store double ");
        store
            .and_then(|s| s.split_once(", ptr "))
            .filter(|(_, to)| to.split(',').next() == Some(slot))
            .is_some_and(|(value, _)| {
                let def = format!("{value} = sitofp i32 ");
                lines.iter().any(|d| d.trim().starts_with(&def))
            })
    });
    let enters = lines
        .last()
        .is_some_and(|l| l.contains(&format!("br label %{generic}")));
    assert!(
        writes_counter && enters,
        "it writes the counter back, then enters the ordinary loop:\n{}",
        lines.join("\n")
    );
    let edges_into = |target: &str| -> usize {
        f.lines()
            .filter_map(|l| l.strip_suffix(':'))
            .filter(|l| *l != "entry.0" && *l != leave && clone.contains(&index(l)))
            .filter(|l| {
                block(f, l).iter().any(|i| {
                    i.split("label %")
                        .skip(1)
                        .any(|t| t == target || t.starts_with(&format!("{target},")))
                })
            })
            .count()
    };
    assert_eq!(
        edges_into(generic),
        0,
        "the copy enters the ordinary loop only through it:\n{f}"
    );
}

/// R-NOPOLL-RESUME, the indexed region (`indexed_owner_loop`): `h = 0.5` fails
/// its entry test, the copy leaves at the `%` with `h` an integer, and the
/// ordinary loop's region then admits. It starts from the counter's slot.
#[test]
fn an_indexed_region_of_the_ordinary_loop_starts_at_the_counter() {
    // The copy exists where the ordinary loop polls: a shadow-stack target.
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let ir = ir(r#"
export function late(v: Float64Array, n: number, k: number): number {
  let h = 0.5;
  for (let i = 0; i < n; i++) {
    const t = v[i];
    if (i < 3) h = (h + t) | 0;
    else h = (h + (t + 0.5) % k) | 0;
  }
  return h;
}
"#);
    let f = func(&ir, "late");
    assert_eq!(labels(f, "nopoll.fast"), 1, "a copy:\n{f}");
    // The ordinary loop is lowered first, so its region is the first one.
    let fast = block_labels(f, "indexed.owner.fast")[0];
    let ctr = block(f, fast)
        .iter()
        .find_map(|l| l.split_once("load i32, ptr ").map(|(_, slot)| slot))
        .unwrap_or_else(|| panic!("no counter load:\n{f}"));
    let seed = f
        .lines()
        .find(|l| l.trim().starts_with("store i32 ") && l.ends_with(&format!(", ptr {ctr}")))
        .unwrap_or_else(|| panic!("no counter seed:\n{f}"));
    assert!(
        seed.trim().starts_with("store i32 %"),
        "a value read at entry, not the init's literal: {seed}\n{f}"
    );
}
