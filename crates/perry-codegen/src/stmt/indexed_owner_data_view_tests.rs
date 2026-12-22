//! R-REGION-DATA-VIEW and `Math.imul` in a region, over source functions with
//! a declared DataView parameter. The behavioural half (against node) is
//! `tests/parity/language/data-view/region-data-view-loops.ts`. Each off
//! switch is checked by rerunning the test it guards, where it must fail.
use super::column_tests::{blocks, func, ir, labels, rerun_in};

const ROWS: &str = r#"
export function rows(dv: DataView, n: number): number {
  let x = 1, s = 0;
  for (let i = 0; i < n; i++) {
    x = (Math.imul(x, 1103515245) + 12345) >>> 0;
    const row = ((x >>> 8) & 32767) << 5;
    s = (s + (dv.getUint32(row + 12, true) ^ dv.getUint32(row + 16, true))) >>> 0;
  }
  return s;
}
"#;

/// `body` as the loop body of a function over `dv` and `o`.
fn looped(body: &str) -> String {
    format!(
        "export function f(dv: DataView, o: number, n: number): number {{\n  let s = 0;\n  \
         for (let i = 0; i < n; i++) {{ {body} }}\n  return s;\n}}\n"
    )
}

/// A row read is a load of its field: no call, no double, no test in the
/// loop but its own, and no poll.
#[test]
fn a_row_read_is_a_plain_load() {
    let ir = ir(ROWS);
    let f = func(&ir, "rows");
    let fast = blocks(f, "indexed.owner.fast");
    assert_eq!(fast.matches(" = load i32, ptr ").count(), 5, "{fast}");
    assert_eq!(fast.matches(", align 1").count(), 2, "{fast}");
    for refused in [" call ", "itofp", "fpto", "double", "br label", "bswap"] {
        assert!(!fast.contains(refused), "{refused}:\n{fast}");
    }
    assert_eq!(labels(f, "indexed.owner.slow"), 1, "a miss path:\n{f}");
}

/// The entry admits the receiver as an accessor call does, and its window
/// leaves room for the last byte of the widest access.
#[test]
fn the_entry_proves_the_receiver_and_the_last_byte() {
    let ir = ir(ROWS);
    let f = func(&ir, "rows");
    let (entry, _) = f.split_once("\nindexed.owner.nonempty.").expect("a region");
    let word = crate::runtime_abi::LAYOUT_ORDINARY_END as i32;
    assert!(
        entry.contains("icmp ult i32 ") && entry.contains(&format!(", {word}\n")),
        "the prototype's word:\n{entry}"
    );
    // The greatest offset, 1048544 + 16, and the 3 bytes past it.
    let end = f
        .lines()
        .find_map(|l| l.trim().strip_suffix(" = add i64 1048544, 16"))
        .expect("the window");
    assert!(f.contains(&format!("= add i64 {end}, 3\n")), "{f}");
    // The bounds test sends a miss to the ordinary loop, which calls the
    // runtime entry for the RangeError.
    assert!(
        blocks(f, "dv.slow").contains("@js_data_view_get_direct"),
        "{f}"
    );
}

#[test]
fn the_switches_restore_the_ordinary_loop() {
    for var in ["PERRY_REGION_DATA_VIEW", "PERRY_REGION_IMUL"] {
        rerun_in("data_view_tests", "a_row_read_is_a_plain_load", var, "0");
    }
}

/// Every Number kind runs in the region, swapped only for the byte order the
/// target does not have.
#[test]
fn each_number_kind_is_one_unaligned_access() {
    for (kind, ty) in [
        ("Int8", "i8"),
        ("Uint8", "i8"),
        ("Int16", "i16"),
        ("Uint16", "i16"),
        ("Int32", "i32"),
        ("Uint32", "i32"),
        ("Float32", "i32"),
        ("Float64", "i64"),
    ] {
        for order in [", true", ", false", ""] {
            let what = format!("{kind}{order}");
            let swaps = usize::from(ty != "i8" && order != ", true");
            let bswap = format!("@llvm.bswap.{ty}(");

            let ir_get = ir(&looped(&format!("s += dv.get{kind}(o + i * 8{order});")));
            let fast = blocks(func(&ir_get, "f"), "indexed.owner.fast");
            let load = format!(" = load {ty}, ptr ");
            assert!(
                fast.lines()
                    .any(|l| l.contains(&load) && l.contains("align 1")),
                "{what}:\n{fast}"
            );
            assert_eq!(fast.matches(&bswap).count(), swaps, "{what}:\n{fast}");

            let ir_set = ir(&looped(&format!("dv.set{kind}(o + i * 8, i{order});")));
            let fast = blocks(func(&ir_set, "f"), "indexed.owner.fast");
            let store = format!("store {ty} ");
            assert!(
                fast.lines()
                    .any(|l| l.contains(&store) && l.contains("align 1")),
                "{what}:\n{fast}"
            );
            assert_eq!(fast.matches(&bswap).count(), swaps, "{what}:\n{fast}");
        }
    }
}

/// A bisection over the keys of a page reads them in its region.
#[test]
fn a_bisection_reads_its_keys_unaligned() {
    let ir = ir(r#"
export function lower(dv: DataView, g: number, n: number, k: number): number {
  let lo = 0, hi = n;
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if (dv.getUint32(g + 4 + 8 * m, true) < k) lo = m + 1;
    else hi = m;
  }
  return lo;
}
"#);
    let step = blocks(func(&ir, "lower"), "indexed.owner.bisect");
    assert!(
        step.contains(", align 1") && !step.contains("@js_"),
        "{step}"
    );
}

/// What the region cannot prove keeps the ordinary loop: a BigInt (it
/// allocates), a byte order known only at run time, a value that may run
/// code, an offset without a window, a receiver the loop writes, and a
/// receiver nothing names a DataView.
#[test]
fn other_accesses_keep_the_ordinary_loop() {
    for body in [
        "s += Number(dv.getBigInt64(o + i * 8, true));",
        "s += dv.getUint32(o + i * 8, n > 3);",
        "dv.setUint32(o + i * 8, dv as any, true); s += dv.byteLength;",
        "s += dv.getUint32(s, true);",
        "s += dv.getUint32(o / 2 + i * o, true);",
        "s += dv.getUint8(i); dv = new DataView(dv.buffer);",
    ] {
        let ir = ir(&looped(body));
        assert_eq!(labels(func(&ir, "f"), "indexed.owner.fast"), 0, "{body}");
    }
    let untyped = looped("s += dv.getUint32(o + i * 8, true);").replace("dv: DataView", "dv: any");
    assert_eq!(labels(func(&ir(&untyped), "f"), "indexed.owner.fast"), 0);
}

/// A store next to another receiver needs disjoint bytes; both accesses of
/// one receiver keep their order without it.
#[test]
fn a_store_beside_another_receiver_tests_their_spans() {
    let source = "export function f(d: DataView, u: Uint8Array, n: number): void {\n  \
                  for (let i = 0; i < n; i++) d.setUint8(i, u[i] + 1);\n}\n";
    let two = ir(source);
    let f = func(&two, "f");
    let fast = blocks(f, "indexed.owner.fast");
    assert!(fast.contains("align 1, !alias.scope"), "{fast}");
    let one = ir(&looped(
        "dv.setUint32(o + i * 4, dv.getUint32(i, true), true);",
    ));
    let fast = blocks(func(&one, "f"), "indexed.owner.fast");
    assert!(
        fast.contains("align 1") && !fast.contains("alias.scope"),
        "{fast}"
    );
}
