//! DYNCODE rule DYN-SRC (ECMA-262 20.2.1.1.1 CreateDynamicFunction, 19.2.1.1
//! PerformEval; DECISIONS 150/235): the Function constructor turns each
//! argument into a string (ToPrimitive, then ToString) and keeps only the
//! text; `eval` returns an argument that is not a string unchanged. Neither
//! gives an argument value to unknown code. The model gave every argument of
//! such a call to unknown code (`unknown_method`), so any call of a value
//! that may be the Function constructor (a callback beside it) let its
//! arguments' fields go ⊤ (`s.code` unproven). Each fixture links the
//! interpreter (`dynamic_code`). The rule tests also run the negative
//! control (`sabotage = "dynsrc"`, the rule off) and assert it fails there.
//! The last test asserts that a call of the function the constructor made
//! keeps its model (a call of an unknown function value).

use super::*;

fn verdict(body: &str, on: bool) -> Verdict {
    let src = format!(
        r#"
        class Src {{ code = 4; toString() {{ return "return 1"; }} }}
        const s = new Src();
        const pick = process.argv.length > 9;
        {body}
        console.log(s.code);
        "#
    );
    let mut cfg = FactsConfig {
        dynamic_code: Some("E14 test: Function constructor".into()),
        ..Default::default()
    };
    if !on {
        cfg.sabotage = Some("dynsrc".into());
    }
    site(&facts_with(&src, cfg), "code").verdict.clone()
}

fn proven(v: &Verdict) -> bool {
    !matches!(v, Verdict::No(_))
}

fn rule_holds(body: &str) {
    let v = verdict(body, true);
    assert!(proven(&v), "rule on: {v:?}");
    let v = verdict(body, false);
    assert!(!proven(&v), "sabotage dynsrc should fail: {v:?}");
}

/// node: prints `4`. A callback that may be the Function constructor:
/// `s` would be source text only.
#[test]
fn a_function_constructor_call_gives_its_arguments_to_no_one() {
    rule_holds(r#"const mk: any = pick ? Function : String; mk(s);"#);
}

/// node: prints `4`. `new` of the same value.
#[test]
fn a_function_constructor_new_gives_its_arguments_to_no_one() {
    rule_holds(r#"const C: any = pick ? Function : String; new C("a", s);"#);
}

/// node: prints `4`. `Function.call(this, ...source)`: the `this` is ignored
/// and the rest is source text.
#[test]
fn function_call_gives_its_arguments_to_no_one() {
    rule_holds(r#"Function.call(s, "a", s);"#);
}

/// node: prints `true` then `4`. An indirect eval returns an argument that is
/// not a string unchanged and runs no code with it.
#[test]
fn an_indirect_eval_of_an_object_returns_it() {
    rule_holds(r#"console.log((0, eval)(s) === s);"#);
}

/// node: prints `4` twice. The function the constructor made is interpreted
/// code, a ⊤ value: the rule leaves a call of it as it was (a call of an
/// unknown function value), so `s` given to it has the same verdict with the
/// rule on and off.
#[test]
fn a_call_of_a_made_function_is_unchanged() {
    let body = r#"const g = Function("a", "return a.code"); console.log(g(s));"#;
    assert_eq!(
        format!("{:?}", verdict(body, true)),
        format!("{:?}", verdict(body, false))
    );
}
