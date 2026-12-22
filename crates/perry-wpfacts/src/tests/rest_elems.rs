//! I32 at rest, PR B (`internals/representation.md` §7): which fused fill Arrays are stored at rest
//! (`rest_elems`), as the dump's `# rest arr` probe lines and the exported
//! element sites report them.

use super::*;
use crate::FactsConfig;

/// The `# rest arr` lines of `src`.
fn arr_lines(src: &str) -> Vec<String> {
    let pf = facts_with(
        src,
        FactsConfig {
            diagnostics: true,
            ..Default::default()
        },
    );
    pf.rep_probe
        .iter()
        .filter(|l| l.starts_with("# rest arr "))
        .cloned()
        .collect()
}

/// The one `# rest arr` line of `src`.
fn arr_line(src: &str) -> String {
    let ls = arr_lines(src);
    assert_eq!(ls.len(), 1, "{ls:#?}");
    ls[0].clone()
}

/// An int Array that only element sites touch, and `extra` beside them.
fn program(extra: &str) -> String {
    format!(
        r#"
const a = new Array(8).fill(0);
function put(i: number, v: number) {{ a[i & 7] = v & 255; }}
function get(i: number): number {{ return a[i & 7] | 0; }}
let s = 0;
for (let i = 0; i < 100; i++) {{ put(i, i * 3); s = (s + get(i + 1)) | 0; }}
{extra}
console.log(s, a.length);
"#
    )
}

#[test]
fn an_int_array_that_only_element_sites_touch_is_at_rest() {
    let line = arr_line(&program(""));
    assert!(line.ends_with(" at_rest=1"), "{line}");
}

#[test]
fn its_element_sites_are_exported_with_the_floor() {
    let src = program("");
    let pf = facts(&src);
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    let at = |text: &str| src.find(text).expect("site in source") as u32 + 1;
    assert_eq!(mb.rest_writes, vec![(at("a[i & 7] = v"), 8)]);
    assert_eq!(mb.rest_reads, vec![(at("a[i & 7] | 0"), 8)]);
    assert_eq!(mb.rest_births.len(), 1, "{:?}", mb.rest_births);
}

#[test]
fn a_generic_reader_keeps_the_array_double() {
    for extra in [
        "console.log(JSON.stringify(a));",
        "console.log(a.indexOf(3));",
        "for (const x of a) s += x;",
        "console.log([...a].length);",
        "console.log(Object.values(a).length);",
        "const [x0] = a; s += x0;",
        "a.fill(1);",
    ] {
        let line = arr_line(&program(extra));
        assert!(line.contains(" at_rest=0 "), "{extra}: {line}");
    }
}

#[test]
fn a_length_that_moves_or_a_non_int_element_keeps_the_array_double() {
    for (extra, why) in [
        ("a.push(1);", ""),
        ("a[0] = 2147483648;", "elem_not"),
        // A possible -0 is tolerated (PR D) unless a use observes its sign.
        ("a[1] = (s & 1) * -1; console.log(1 / a[1]);", "elem_not"),
        ("a[2] = s / 3;", "elem_not"),
    ] {
        let line = arr_line(&program(extra));
        assert!(
            line.contains(" at_rest=0 ") && line.contains(why),
            "{extra}: {line}"
        );
    }
}

#[test]
fn a_site_shared_with_another_array_keeps_both_double() {
    let line = arr_line(&program(
        "const b = [1, 2, 3]; const c = s > 5 ? a : b; s += c[1] | 0;",
    ));
    assert!(line.contains(" at_rest=0 why=mixed_site "), "{line}");
}

#[test]
fn only_a_fused_fill_birth_is_a_candidate() {
    let src = r#"
const a = new Array(8);
for (let i = 0; i < 8; i++) a[i] = i & 3;
console.log(a[3] | 0);
"#;
    assert!(arr_lines(src).is_empty(), "{:#?}", arr_lines(src));
}

/// I32 at rest B2: a class field's `Arr` representation carries the storage
/// kind of the Arrays it holds (`rest_elems::mark_fields`), which the
/// derive could not know before the admission.
#[test]
fn a_field_holding_an_at_rest_array_has_an_at_rest_rep() {
    let field = |extra: &str| {
        let src = format!(
            r#"
class Grid {{
  cells: number[] = new Array(16).fill(0);
  at(i: number): number {{ return this.cells[i & 15] | 0; }}
  put(i: number, v: number): void {{ this.cells[i & 15] = v & 255; }}
}}
const g = new Grid();
let s = 0;
for (let i = 0; i < 64; i++) {{ g.put(i, i * 5); s = (s + g.at(i + 1)) | 0; }}
{extra}
console.log(s);
"#
        );
        let pf = facts(&src);
        let f = tmpl(&pf, "Grid")
            .fields
            .iter()
            .find(|f| f.key == "cells")
            .expect("cells")
            .rep;
        match f {
            crate::Rep::Arr(r) => (r.at_rest, arr_line(&src)),
            other => panic!("cells is {other:?}"),
        }
    };
    let (rest, line) = field("");
    assert!(rest && line.ends_with(" at_rest=1"), "{line}");
    // Negative control: a generic reader keeps the Array double, and the
    // field's representation says so.
    let (rest, line) = field("console.log(JSON.stringify(g.cells));");
    assert!(!rest && line.contains(" at_rest=0 "), "{line}");
}

/// The capacity reservation: a length that moves inside a small hull
/// (`hi <= 2 * lo`, `hi <= 1024`) is at rest, its birth reserves `hi`, and
/// the floor stays the birth length.
#[test]
fn a_length_that_moves_inside_a_small_hull_reserves_its_upper_bound() {
    let src = program("function grow(i: number, v: number) { a[i & 15] = v & 255; }\ngrow(s, 3);");
    let line = arr_line(&src);
    assert!(line.ends_with(" at_rest=1 cap=16"), "{line}");
    let pf = facts(&src);
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    assert_eq!(mb.rest_births.len(), 1, "{:?}", mb.rest_births);
    assert_eq!(mb.rest_reserves, vec![(mb.rest_births[0], 16)]);
    assert_eq!(mb.rest_writes.len(), 2, "{:?}", mb.rest_writes);
    assert!(mb.rest_writes.iter().all(|&(_, floor)| floor == 8));
    assert!(mb.rest_reads.iter().all(|&(_, floor)| floor == 8));
    // A fixed length reserves nothing.
    let pf = facts(&program(""));
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    assert_eq!(mb.rest_births.len(), 1);
    assert!(mb.rest_reserves.is_empty(), "{:?}", mb.rest_reserves);
}

/// Negative controls of the reservation: a hull past twice the birth
/// length, a hull past 1024 slots, and a key that is no integer interval.
#[test]
fn a_hull_over_the_cap_or_unbounded_keeps_the_array_double() {
    for (extra, why) in [
        (
            "function grow(i: number) { a[i & 31] = 1; }\ngrow(s);",
            "why=length_over_cap len=[8,32]",
        ),
        (
            "function grow(i: number) { a[i / 3] = 1; }\ngrow(s);",
            "why=length_moves len=top",
        ),
    ] {
        let line = arr_line(&program(extra));
        assert!(
            line.contains(" at_rest=0 ") && line.contains(why),
            "{extra}: {line}"
        );
    }
    let big = |key: &str| {
        format!(
            r#"
const a = new Array(1000).fill(0);
function put(i: number, v: number) {{ a[{key}] = v & 255; }}
function get(i: number): number {{ return a[i & 511] | 0; }}
let s = 0;
for (let i = 0; i < 100; i++) {{ put(i, i * 3); s = (s + get(i + 1)) | 0; }}
put(1023, 1);
console.log(s, a.length);
"#
        )
    };
    let line = arr_line(&big("i & 1023"));
    assert!(line.ends_with(" at_rest=1 cap=1024"), "{line}");
    let line = arr_line(&big("(i & 1023) + 512"));
    assert!(
        line.contains(" at_rest=0 why=length_over_cap len=[1000,1536]"),
        "{line}"
    );
}

/// A class whose `tab` field is born `[]` and filled by pushes in the
/// constructor: `ctor` is the constructor body, `extra` class members, and
/// `after` module code.
fn pushed(init: &str, ctor: &str, extra: &str, after: &str) -> String {
    format!(
        r#"
class T {{
  private tab: number[] = {init};
  private h = 0;
  constructor() {{
    let seed = 0x6d2b79f5;
    {ctor}
  }}
  mix(k: number): void {{ this.h ^= this.tab[k & 15] ?? 0; }}
  get(): number {{ return this.h; }}
  {extra}
}}
const t = new T();
for (let i = 0; i < 100; i++) t.mix(i);
{after}
console.log(t.get());
"#
    )
}

const FILL: &str =
    "for (let i = 0; i < 4 * 4; i++) { seed ^= seed << 13; seed ^= seed >>> 17; this.tab.push(seed); }";

/// Push-filled births (`push_fills`): an Array born empty by a field
/// initializer and filled by a counted loop of pushes in the constructor is
/// at rest, with its final length as its floor, and its fill pushes are
/// exported with that length.
#[test]
fn a_push_filled_field_array_is_at_rest_with_its_final_length() {
    for init in ["[]", "new Array()"] {
        let src = pushed(init, FILL, "", "");
        let line = arr_line(&src);
        assert!(line.ends_with(" at_rest=1 push_fill=16"), "{init}: {line}");
        let pf = facts(&src);
        let mb = pf.bindings_for("t.ts").expect("module bindings");
        let at = |text: &str| src.find(text).expect("site in source") as u32 + 1;
        assert_eq!(mb.rest_pushes, vec![(at("tab.push(seed)"), 16)]);
        assert_eq!(mb.rest_reads, vec![(at("this.tab[k & 15]"), 16)]);
        assert!(mb.rest_births.is_empty(), "{:?}", mb.rest_births);
    }
    // Straight-line pushes and two loops add up.
    let src = pushed(
        "[]",
        "this.tab.push(1); for (let i = 2; i <= 9; i++) { this.tab.push(i); } \
         for (let j = 0; j < 7; j++) { this.tab.push(seed + j | 0); }",
        "",
        "",
    );
    let line = arr_line(&src);
    assert!(line.ends_with(" at_rest=1 push_fill=16"), "{line}");
}

/// Negative controls of the fill phase: every one keeps the Array an
/// ordinary one (no fill, so no `# rest arr` line, or a refusal).
#[test]
fn a_fill_that_is_not_proven_keeps_the_array_ordinary() {
    let none = |ctor: &str, extra: &str, after: &str, what: &str| {
        let ls = arr_lines(&pushed("[]", ctor, extra, after));
        assert!(
            ls.iter().all(|l| !l.contains(" at_rest=1")),
            "{what}: {ls:#?}"
        );
        let pf = facts(&pushed("[]", ctor, extra, after));
        let mb = pf.bindings_for("t.ts").expect("module bindings");
        assert!(mb.rest_pushes.is_empty(), "{what}: {:?}", mb.rest_pushes);
    };
    // A push after the fill (a method appends).
    none(
        FILL,
        "add(v: number): void { this.tab.push(v | 0); }",
        "t.add(3);",
        "late push",
    );
    // A value that is no int32.
    none(
        "for (let i = 0; i < 16; i++) { this.tab.push(i / 3); }",
        "",
        "",
        "not int32",
    );
    // A generic reader.
    for (extra, after) in [
        (
            "dump(): string { return JSON.stringify(this.tab); }",
            "console.log(t.dump());",
        ),
        (
            "keys(): string[] { return Object.keys(this.tab); }",
            "console.log(t.keys().length);",
        ),
        ("show(): void { console.log(this.tab); }", "t.show();"),
    ] {
        none(FILL, extra, after, extra);
    }
    // A trip count that is no constant.
    none(
        "const n = seed & 15; for (let i = 0; i < n; i++) { this.tab.push(i); }",
        "",
        "",
        "unbounded loop",
    );
    // A conditional push, a `break`, and a counter the body writes.
    none(
        "for (let i = 0; i < 16; i++) { if (i !== 5) this.tab.push(i); }",
        "",
        "",
        "conditional push",
    );
    none(
        "for (let i = 0; i < 16; i++) { if (seed === i) break; this.tab.push(i); }",
        "",
        "",
        "break",
    );
    none(
        "for (let i = 0; i < 16; i++) { this.tab.push(i); i += seed & 1; }",
        "",
        "",
        "written counter",
    );
    // A read inside the fill, and a leak of `this` before it.
    none(
        "for (let i = 0; i < 16; i++) { this.tab.push(i); seed ^= this.tab.length; }",
        "",
        "",
        "read in the fill",
    );
    none(
        &format!("this.get(); {FILL}"),
        "",
        "",
        "method call before the fill",
    );
    none(
        &format!("if (seed === 1) return; {FILL}"),
        "",
        "",
        "early return",
    );
}

/// The length and the floor of a push-filled Array hold for a double Array
/// too (no at-rest admission): its length is the final one.
#[test]
fn a_push_filled_double_array_has_its_final_length() {
    let src = pushed(
        "[]",
        "for (let i = 0; i < 16; i++) { this.tab.push(i / 3); }",
        "",
        "",
    );
    let pf = facts(&src);
    let f = tmpl(&pf, "T")
        .fields
        .iter()
        .find(|f| f.key == "tab")
        .expect("tab")
        .rep;
    match f {
        crate::Rep::Arr(r) => {
            assert!(!r.at_rest && r.fixed && r.dense && r.floor == 16, "{r:?}")
        }
        other => panic!("tab is {other:?}"),
    }
}

/// A function that bears an Array, inlined twice: two births at one offset,
/// which codegen encodes alike. One of them is read by a generic reader.
#[test]
fn two_births_at_one_offset_are_both_at_rest_or_neither() {
    let src = program("const b = new Array(8).fill(0); console.log(JSON.stringify(b));");
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let births = |hir: &perry_hir::Module| {
        let pf = crate::compute(&[("t.ts".to_string(), hir)], &FactsConfig::default());
        let mb = pf.bindings_for("t.ts").expect("module bindings");
        (mb.rest_births.clone(), mb.rest_writes.len())
    };
    let member = |text: &str| (src.find(text).unwrap() + text.rfind('.').unwrap() + 2) as u32;
    let first = member("const a = new Array(8).fill");
    let second = member("const b = new Array(8).fill");
    assert_eq!(births(&hir), (vec![first], 1));
    let mut moved = 0;
    for stmt in &mut hir.init {
        let perry_hir::Stmt::Let {
            init: Some(perry_hir::Expr::Call { callee, .. }),
            ..
        } = stmt
        else {
            continue;
        };
        if let perry_hir::Expr::PropertyGet { byte_offset, .. } = callee.as_mut() {
            if *byte_offset == second {
                *byte_offset = first;
                moved += 1;
            }
        }
    }
    assert_eq!(moved, 1);
    assert_eq!(births(&hir), (Vec::new(), 0));
}
