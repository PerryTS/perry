//! REFLAPPLY: a call of a `Reflect` static as a VALUE (`const { apply,
//! construct } = Reflect; apply(f, t, args)`, DOMPurify's `typeof Reflect
//! !== 'undefined' && Reflect` destructure, an aliased `Reflect`) runs the
//! steps of the direct call by name, not the unknown-callee model: its
//! arguments reach only the function it calls, and its result is that
//! function's (Feather PerryCode STOP: `result: argument of builtin
//! Reflect.apply`, unknown.rs:138, at DOMPurify's `return apply(func,
//! thisArg, args)`).
use super::*;

fn whole(src: &str) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    crate::compute(&[(path, &hir)], &FactsConfig::default())
}

/// The escape of the `t.ts` template that has an own field `key`.
fn escape_with_field(pf: &ProgramFacts, key: &str) -> Option<String> {
    pf.templates
        .iter()
        .filter(|t| t.display.starts_with("t.ts"))
        .find(|t| t.fields.iter().any(|f| f.key == key))
        .unwrap_or_else(|| panic!("no t.ts template with field {key}\n{}", pf.dump_text()))
        .escape
        .clone()
}

/// Neither the object handed through the call (`pa`) nor the object
/// stored into its result (`pc`, ⊤ if the result were unknown) escapes.
fn assert_kept(src: &str) {
    assert_kept_keys(src, &["pa", "pc"]);
}

fn assert_kept_keys(src: &str, keys: &[&str]) {
    let pf = whole(src);
    for &key in keys {
        assert_eq!(
            escape_with_field(&pf, key),
            None,
            "{key}\n{}",
            pf.dump_text()
        );
    }
}

#[test]
fn destructured_reflect_apply_calls_its_target() {
    assert_kept(
        r#"
const { apply } = Reflect;
function id(this: any, a: any) { return a; }
const r: any = apply(id, null, [{ pa: 1 }]);
r.q = { pc: 3 };
console.log(r.pa, r.q.pc);
"#,
    );
}

#[test]
fn aliased_reflect_apply_value_calls_its_target() {
    assert_kept(
        r#"
var ap = Reflect.apply;
function id(this: any, a: any) { return a; }
const r: any = ap(id, null, [{ pa: 1 }]);
r.q = { pc: 3 };
console.log(r.pa, r.q.pc);
"#,
    );
}

#[test]
fn apply_binds_this_to_its_second_argument() {
    assert_kept(
        r#"
const { apply } = Reflect;
function self(this: any) { return this; }
const r: any = apply(self, { pa: 1 }, []);
r.q = { pc: 3 };
console.log(r.pa, r.q.pc);
"#,
    );
}

#[test]
fn destructured_reflect_construct_constructs_its_target() {
    assert_kept(
        r#"
const { construct } = Reflect;
class C { v: any; constructor(o: any) { this.v = o; } }
const c: any = construct(C, [{ pa: 1 }]);
c.v.q = { pc: 3 };
console.log(c.v.pa, c.v.q.pc, c instanceof C);
"#,
    );
}

#[test]
fn reflect_namespace_through_a_variable_runs_get() {
    assert_kept(
        r#"
const R: any = Reflect;
const o = { k: { pa: 1 } };
const r: any = R.get(o, "k");
r.q = { pc: 3 };
console.log(r.pa, r.q.pc);
"#,
    );
}

// The STOP's shape: DOMPurify's guarded destructure, a program fallback
// for an absent `apply` (the call site's callees are the builtin and the
// program function), and a wrapper the callers go through.
#[test]
fn dompurify_guarded_destructure_with_a_program_fallback() {
    assert_kept_keys(
        r#"
let { apply, construct } = typeof Reflect !== "undefined" && (Reflect as any);
if (!apply) {
  apply = function apply2(fun: any, thisValue: any, args: any) {
    return fun.apply(thisValue, args);
  };
}
if (!construct) {
  construct = function (Func: any, args: any) {
    return new Func(...args);
  };
}
function unapply(func: any) {
  return function (thisArg: any, ...args: any[]) {
    return apply(func, thisArg, args);
  };
}
function first(this: any, a: any) { return a; }
const call = unapply(first);
const r: any = call(null, { pa: 1 });
r.q = { pc: 3 };
class C { v: any; constructor(o: any) { this.v = o; } }
const c: any = construct(C, [{ pd: 4 }]);
console.log(r.pa, r.q.pc, c.v.pd);
"#,
        &["pa", "pc", "pd"],
    );
}

// Control: an unknown function value called the same way still hands its
// arguments to unknown code.
#[test]
fn an_unknown_function_value_still_escapes_its_arguments() {
    let pf = whole(
        r#"
const f: any = new Function(process.argv[2]);
const r: any = f(null, null, [{ pa: 1 }]);
console.log(r);
"#,
    );
    assert!(escape_with_field(&pf, "pa").is_some(), "{}", pf.dump_text());
}
