//! BOOLVAL: `!x` and `typeof x === "undefined"` give the Boolean the values
//! of `x` select (ECMA-262 13.5.7.1, 13.5.3), so an `if` arm their test
//! never selects does not run (DEADARM). Feather PerryCode STOP
//! (escaped_beside_top, escape.rs): DOMPurify's `if (!apply) apply =
//! function apply2(func, thisArg, ...args) { return func.apply(thisArg,
//! args); }` ran although `apply` is `Reflect.apply`, and `func.apply` handed
//! a RegExp match's `groups` to every builtin function the shared `unapply`
//! closure holds.
use super::*;

/// The objects the field `key` of the `t.ts` templates can hold.
fn objs(pf: &ProgramFacts, key: &str) -> (bool, usize) {
    let fs: Vec<_> = pf
        .templates
        .iter()
        .flat_map(|t| &t.fields)
        .filter(|f| f.key == key)
        .collect();
    assert!(!fs.is_empty(), "no field {key}\n{}", pf.dump_text());
    let k = &fs[0].kind;
    (k.top, k.objs.len())
}

fn src(head: &str) -> String {
    format!(
        r#"
const holder: any = {{ hit: null, keep: null }};
{head}
holder.keep = {{ k: 1 }};
console.log(holder.hit, holder.keep);
"#
    )
}

fn never(head: &str) {
    let pf = facts(&src(head));
    let (top, n) = objs(&pf, "hit");
    assert!(
        !top && n == 0,
        "the arm ran: top {top} objs {n}\n{}",
        pf.dump_text()
    );
    assert_eq!(objs(&pf, "keep"), (false, 1));
}

fn runs(head: &str) {
    let pf = facts(&src(head));
    let (top, n) = objs(&pf, "hit");
    assert!(top || n > 0, "the arm did not run\n{}", pf.dump_text());
}

/// The STOP's shape: `Reflect` is the realm's namespace, so the guarded
/// destructure gives `Reflect.apply` only and `!apply` is false.
#[test]
fn dompurify_reflect_fallback_arm_does_not_run() {
    never(
        r#"
var _ref = typeof Reflect !== "undefined" && (Reflect as any);
var apply = _ref.apply;
if (!apply) {
  apply = function apply2(func: any, thisArg: any, ...args: any[]) {
    holder.hit = { h: 1 };
    return func.apply(thisArg, args);
  };
}
function unapply(func: any) {
  return function (thisArg: any, ...args: any[]) {
    return apply(func, thisArg, args);
  };
}
const lower = unapply(String.prototype.toLowerCase);
console.log(lower("A"));
"#,
    );
}

#[test]
fn not_of_an_object_is_false() {
    never(
        r#"
const o: any = { a: 1 };
if (!o) holder.hit = { h: 1 };
"#,
    );
}

#[test]
fn typeof_of_an_object_is_not_undefined() {
    never(
        r#"
const o: any = { a: 1 };
if (typeof o === "undefined") holder.hit = { h: 1 };
if (typeof o == "undefined") holder.hit = { h: 2 };
if (!(typeof o !== "undefined")) holder.hit = { h: 3 };
"#,
    );
}

// Controls: a value that may be falsy (`undefined`) selects the arm.
#[test]
fn not_of_a_maybe_undefined_value_may_be_true() {
    runs(
        r#"
const o: any = process.argv.length > 9 ? { a: 1 } : undefined;
if (!o) holder.hit = { h: 1 };
"#,
    );
}

#[test]
fn typeof_of_a_maybe_undefined_value_may_be_undefined() {
    runs(
        r#"
const o: any = process.argv.length > 9 ? { a: 1 } : undefined;
if (typeof o === "undefined") holder.hit = { h: 1 };
"#,
    );
}

#[test]
fn not_of_zero_may_be_true() {
    runs(
        r#"
const n: number = process.argv.length - 1;
if (!n) holder.hit = { h: 1 };
"#,
    );
}
