//! Rule R-OBS-BIRTH: the shared (observation) node of a birth slot observes
//! every instance's birth. A literal born in a summarized body is one token
//! per instance; the shared node holds its template token, whose state is
//! the birth state (no run's effect reaches an obs node). A closure's shared
//! body reads its captures off that shared node, and a binding there has no
//! instance copy to join, so before the rule it read the template alone: a
//! callee's push was missed and the length folded to the birth length
//! (TMPL1 audit, 23 of 104 programs wrong, every one a false proof).
//! `PERRY_FACTS_OBS_BIRTH=0` / `PERRY_FACTS_SABOTAGE=obsbirth` turn the rule
//! off: every `*_sees_the_callee_push` test here then fails.
//!
//! One test per carrier class the audit found; each comment gives node's
//! output for the program.

use super::*;
use crate::bindings::{BindingFacts, Rep};
use crate::FactsConfig;

/// The facts of the one `let`/`const` named `name` anywhere in the program.
fn local_in(pf: &ProgramFacts, src: &str, name: &str) -> BindingFacts {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let text = format!("{hir:?}");
    let at = text
        .find(&format!("name: \"{name}\""))
        .unwrap_or_else(|| panic!("local {name}"));
    let head = &text[..at];
    let id: u32 = head[head.rfind("Let { id: ").expect("a let") + "Let { id: ".len()..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .expect("an id");
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    mb.locals
        .iter()
        .find(|(l, _)| *l == id)
        .unwrap_or_else(|| panic!("local {id} ({name})"))
        .1
        .clone()
}

fn off() -> FactsConfig {
    FactsConfig {
        sabotage: Some("obsbirth".into()),
        ..FactsConfig::default()
    }
}

/// `alias` holds the grown Array: no constant length, no fixed rep.
fn assert_grown(src: &str, alias: &str) {
    let pf = facts_with(src, FactsConfig::default());
    let b = local_in(&pf, src, alias);
    assert_eq!(b.const_length, None, "{alias}: {b:?}");
    assert!(!b.immutable_array, "{alias}: {b:?}");
    if let Rep::Arr(r) = &b.rep {
        assert!(!r.fixed && !r.im, "{alias}: {r:?}");
    }
}

/// `n` (a length read) is not the birth length 0.
fn assert_len_not_birth(src: &str, n: &str) {
    let pf = facts_with(src, FactsConfig::default());
    let b = local_in(&pf, src, n);
    assert_ne!(b.int_range, Some((0, 0)), "{n}: {b:?}");
}

// node: 50
const ARROW: &str = r#"
function mut(xs: number[]): void { for (let i = 0; i < 50; i++) xs.push(i); }
function main(): void {
  const a: number[] = [];
  mut(a);
  const f = (): string => { const b = a; const n = b.length; return String(n); };
  console.log(f());
}
main();
"#;

#[test]
fn an_arrow_alias_sees_the_callee_push() {
    assert_grown(ARROW, "b");
    assert_len_not_birth(ARROW, "n");
}

#[test]
fn the_switch_off_claims_the_birth_length() {
    // Negative control: the closure's binding holds the template alone and
    // folds the length to 0 (node prints 50).
    let pf = facts_with(ARROW, off());
    let b = local_in(&pf, ARROW, "b");
    assert_eq!(b.const_length, Some(0), "{b:?}");
}

// node: 50 (a default parameter: no alias statement at all)
const DEFAULT_PARAM: &str = r#"
function mut(a: number[]): void { for (let i = 0; i < 50; i++) a.push(i); }
function main(): void {
  const a: number[] = [];
  mut(a);
  const f = (b: number[] = a): string => { const n = b.length; return String(n); };
  console.log(f());
}
main();
"#;

#[test]
fn a_default_parameter_sees_the_callee_push() {
    assert_len_not_birth(DEFAULT_PARAM, "n");
}

// node: 2000
const FN_EXPR: &str = r#"
function grow(a: number[]): void { for (let i = 0; i < 2000; i++) a.push(i); }
function main(): void {
  const a: number[] = [];
  grow(a);
  const f = function (): string { const fb = a; const n = fb.length; return String(n); };
  console.log(f());
}
main();
"#;

#[test]
fn a_function_expression_alias_sees_the_callee_push() {
    assert_grown(FN_EXPR, "fb");
    assert_len_not_birth(FN_EXPR, "n");
}

// node: 2000
const NESTED: &str = r#"
function grow(a: number[]): void { for (let i = 0; i < 2000; i++) a.push(i); }
function main(): void {
  const a: number[] = [];
  grow(a);
  const f = (): string => {
    const g = (): number => { const nb = a; return nb.length; };
    return String(g());
  };
  console.log(f());
}
main();
"#;

#[test]
fn a_closure_in_a_closure_sees_the_callee_push() {
    assert_grown(NESTED, "nb");
}

// node: 2000
const ASYNC: &str = r#"
function grow(a: number[]): void { for (let i = 0; i < 2000; i++) a.push(i); }
function main(): void {
  const a: number[] = [];
  grow(a);
  const f = async (): Promise<string> => { const ab = a; return String(ab.length); };
  f().then((s) => console.log(s));
}
main();
"#;

#[test]
fn an_async_closure_sees_the_callee_push() {
    assert_grown(ASYNC, "ab");
}

// node: 2000
const GENERATOR: &str = r#"
function grow(a: number[]): void { for (let i = 0; i < 2000; i++) a.push(i); }
function main(): void {
  const a: number[] = [];
  grow(a);
  const f = function* (): Generator<number> { const gb = a; yield gb.length; };
  console.log(String(f().next().value));
}
main();
"#;

#[test]
fn a_generator_closure_sees_the_callee_push() {
    assert_grown(GENERATOR, "gb");
}

// node: 2000
const CALLBACK: &str = r#"
function grow(a: number[]): void { for (let i = 0; i < 2000; i++) a.push(i); }
function main(): void {
  const a: number[] = [];
  grow(a);
  [1].forEach(() => { const cb = a; console.log(String(cb.length)); });
}
main();
"#;

#[test]
fn a_callback_sees_the_callee_push() {
    assert_grown(CALLBACK, "cb");
}

// node: 2000
const ESCAPED: &str = r#"
function grow(a: number[]): void { for (let i = 0; i < 2000; i++) a.push(i); }
const fs: Array<() => string> = [];
function main(): void {
  const a: number[] = [];
  grow(a);
  fs.push(() => { const eb = a; return String(eb.length); });
}
main();
console.log(fs[0]());
"#;

#[test]
fn an_escaped_closure_sees_the_callee_push() {
    assert_grown(ESCAPED, "eb");
}

// node: 100,198 (the stores land; the length must not fold to 0)
const STORE_AFTER_GROW: &str = r#"
function mut(a: number[]): void { for (let i = 0; i < 100; i++) a.push(i); }
function main(): void {
  const a: number[] = [];
  mut(a);
  const f = (): string => {
    const sb = a;
    for (let i = 0; i < 100; i++) sb[i] = i * 2;
    return sb.length + ',' + sb[99];
  };
  console.log(f());
}
main();
"#;

#[test]
fn a_store_loop_through_an_alias_sees_the_callee_push() {
    assert_grown(STORE_AFTER_GROW, "sb");
}

// Precision keepers. node: 3 / 1.5,2.5
const KEPT: &str = r#"
function sum(xs: number[]): number { let s = 0; for (let i = 0; i < xs.length; i++) s += xs[i]; return s; }
function main(): void {
  const a: number[] = [1.5, 2.5, 3.5];
  console.log(sum(a));
  const f = (): string => { const kb = a; const kn = kb.length; return String(kn) + ',' + kb[0]; };
  console.log(f());
}
main();
"#;

#[test]
fn a_template_no_run_grows_keeps_its_constant_length() {
    let pf = facts_with(KEPT, FactsConfig::default());
    let b = local_in(&pf, KEPT, "kb");
    assert_eq!(b.const_length, Some(3), "{b:?}");
    let n = local_in(&pf, KEPT, "kn");
    assert_eq!(n.int_range, Some((3, 3)), "{n:?}");
}

#[test]
fn a_template_no_run_grows_keeps_every_fact() {
    // Elements, kinds, rep: the rule adds the instance tokens, whose life
    // state equals the birth state here, so nothing moves.
    let on = facts_with(KEPT, FactsConfig::default());
    let off = facts_with(KEPT, off());
    for name in ["a", "kb", "kn"] {
        let x = local_in(&on, KEPT, name);
        let y = local_in(&off, KEPT, name);
        assert_eq!(format!("{x:?}"), format!("{y:?}"), "{name}");
    }
}

#[test]
fn the_birth_body_s_own_local_is_unchanged() {
    // `a` in main already joined its instance copies before the rule.
    let on = facts_with(ARROW, FactsConfig::default());
    let off = facts_with(ARROW, off());
    let x = local_in(&on, ARROW, "a");
    let y = local_in(&off, ARROW, "a");
    assert_eq!(x.const_length, None, "{x:?}");
    assert_eq!(format!("{x:?}"), format!("{y:?}"));
}
