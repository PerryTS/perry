//! AWAITSENT1: the result of a settled resume (`AsyncStepResumeNow`) is the
//! settled value OR the decline sentinel. The async-step lowering stores it in
//! `__step_resumed` and `AsyncStepDeclined` reads it back, so that binding
//! never holds only Numbers: no int32 (i32 slot), Number or
//! Number-or-undefined claim. The not-declined branch reads the settled value
//! alone (`AsyncStepAdmitted`), so the user's local keeps its exact interval.
//!
//! The false proof this replaces: with every awaited value an int32 and an
//! int demand on the user's local (`code === 130`), `__step_resumed` was
//! proven int32, took an i32 slot, the sentinel became 0 there and the step
//! never saw the decline: a pending await resumed at once with 0.

use super::*;
use crate::model::prim;
use std::collections::HashMap;

/// Facts for `src` after the async/generator transforms the compile pipeline
/// runs, under an optional negative control.
fn solve(src: &str, sabotage: Option<&str>) -> (perry_hir::Module, ProgramFacts) {
    let ast = perry_parser::parse_typescript(src, "t.ts").unwrap();
    let mut hir = perry_hir::lower_module(&ast, "t", "t.ts").unwrap();
    perry_transform::transform_async_to_generator(&mut hir);
    perry_transform::transform_generators(&mut hir);
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    cfg.sabotage = sabotage.map(str::to_owned);
    let pf = compute(&[("t.ts".into(), &hir)], &cfg);
    (hir, pf)
}

/// What codegen reads from a binding: (number, int32 interval).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Claim {
    number: bool,
    undef_number: bool,
    int32: Option<(i64, i64)>,
}

fn claim(b: &crate::bindings::BindingFacts) -> Claim {
    let plain = !b.other && b.class_ids.is_empty();
    let number = plain && b.prims == prim::NUM;
    let undef_number =
        plain && b.prims & prim::NUM != 0 && b.prims & !(prim::NUM | prim::UNDEF) == 0;
    let int32 = b
        .int_range
        .filter(|&(lo, hi)| number && lo >= i64::from(i32::MIN) && hi <= i64::from(i32::MAX));
    Claim {
        number,
        undef_number,
        int32,
    }
}

/// Every `Let` named `name` (by HIR id) with its claim.
fn claims(src: &str, sabotage: Option<&str>, name: &str) -> Vec<Claim> {
    let (hir, pf) = solve(src, sabotage);
    let text = format!("{hir:?}");
    let mut ids: Vec<u32> = Vec::new();
    let mut rest = text.as_str();
    while let Some(i) = rest.find("Let {") {
        rest = &rest[i + 5..];
        let head = &rest[..rest.len().min(400)];
        let (Some(a), Some(b)) = (head.find(" id: "), head.find("name: \"")) else {
            continue;
        };
        let id: String = head[a + 5..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        let n: String = head[b + 7..].chars().take_while(|c| *c != '"').collect();
        if n == name
            && let Ok(id) = id.parse::<u32>()
        {
            ids.push(id);
        }
    }
    assert!(!ids.is_empty(), "no let {name}");
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    let by_id: HashMap<u32, Claim> = mb.locals.iter().map(|(id, b)| (*id, claim(b))).collect();
    ids.iter().filter_map(|id| by_id.get(id).copied()).collect()
}

/// TUIREG1's reduced program (Freehand-tui `Ui.run`): node prints
/// `code 7 number true`.
const REPRO: &str = "function make(): Promise<number> {\n\
  let settle: ((c: number) => void) | null = null\n\
  const p = new Promise<number>((resolve) => { settle = resolve })\n\
  setTimeout(() => settle?.(7), 30)\n\
  return p\n\
}\n\
async function run() {\n\
  const t0 = Date.now()\n\
  const code = await make()\n\
  console.log(\"code\", code, typeof code, Date.now() - t0 >= 25)\n\
  if (code === 130) console.log(\"int\")\n\
}\n\
run()\n";

const LATER: &str = "function later(v: number): Promise<number> { return new Promise<number>((r) => setTimeout(() => r(v), 5)) }\n";

/// No `__step_resumed` of `src` carries a Number claim.
fn resumed_unclaimed(src: &str) {
    let cs = claims(src, None, "__step_resumed");
    assert!(!cs.is_empty(), "no __step_resumed binding has facts");
    for c in &cs {
        assert!(
            !c.number && !c.undef_number && c.int32.is_none(),
            "__step_resumed holds the decline sentinel: {c:?}"
        );
    }
}

#[test]
fn the_resume_result_holds_the_decline_sentinel() {
    resumed_unclaimed(REPRO);
}

/// The negative control: the old rule (settled value only) proves the
/// probe's result int32, the false proof `PERRY_VERIFY_FACTS=1` reported
/// (exit 86, `int32 input local`, observed the TDZ sentinel).
#[test]
fn sabotage_declined_restores_the_false_int32_proof() {
    let cs = claims(REPRO, Some("declined"), "__step_resumed");
    assert!(
        cs.iter().any(|c| c.int32.is_some()),
        "without the sentinel the probe's result is proven int32: {cs:?}"
    );
}

/// The user's local reads the settled value alone (`AsyncStepAdmitted`):
/// it keeps exactly the claim it had under the old rule (the frame local is
/// born `undefined`, so it is a Number-or-undefined, not an int32, either
/// way); only the probe's own binding loses its claim.
fn user_local_unchanged(src: &str, name: &str) {
    let fix = claims(src, None, name);
    let old = claims(src, Some("declined"), name);
    assert!(!fix.is_empty());
    assert_eq!(
        fix, old,
        "{name}: the fix must not lose a fact of the user's local"
    );
    assert!(fix.iter().all(|c| c.undef_number), "{name}: {fix:?}");
}

#[test]
fn the_user_local_keeps_its_claim() {
    user_local_unchanged(REPRO, "code");
}

#[test]
fn await_in_a_loop() {
    let src = format!(
        "{LATER}async function run() {{ let sum = 0; for (let i = 0; i < 3; i++) {{ const c = await later(i + 1); if (c === 130) sum += 100; sum += c }} console.log(sum) }}\nrun()\n"
    );
    resumed_unclaimed(&src);
}

#[test]
fn two_awaits_and_an_async_arrow_and_method() {
    let src = format!(
        "{LATER}async function run() {{ const a = await later(3); const b = await Promise.resolve(4); if (a === 130 || b === 130) console.log(1); console.log(a + b) }}\n\
const f = async () => {{ const c = await later(7); if (c < 3) console.log(c) }}\n\
class K {{ async m() {{ const c = await later(7); console.log(c + 1) }} }}\n\
run(); f(); new K().m()\n"
    );
    resumed_unclaimed(&src);
}

#[test]
fn async_generator_resume_values() {
    let src = "async function* g() { let s = 0; for (let i = 0; i < 3; i++) { const r: number = yield s; if (r === 130) s += 100; s += r } return s }\n\
async function run() { const it = g(); await it.next(); await it.next(1); await it.next(2); const z = await it.next(3); console.log(z.value) }\n\
run()\n";
    let (hir, _) = solve(src, None);
    if format!("{hir:?}").contains("__step_resumed") {
        resumed_unclaimed(src);
    }
}

/// An already settled await still takes the probe (and stays fast): only the
/// probe's own binding loses the claim; the user's locals keep theirs.
#[test]
fn a_settled_await_keeps_the_users_claims() {
    let src = "async function run() { const c = await Promise.resolve(7); const d = await 8; if (c === 130 || d === 130) console.log(1); console.log(c, d) }\nrun()\n";
    resumed_unclaimed(src);
    user_local_unchanged(src, "c");
    user_local_unchanged(src, "d");
}
