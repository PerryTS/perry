//! THROW1 rule THROW-EXTENT (ECMA-262 14.15.3 TryStatement, 7.4 completion
//! records; DECISIONS 150/235): a throw completion travels only up the call
//! stack, so interpreted code catches a thrown value only when the throw
//! happens inside a call interpreted code made, directly or through the
//! compiled callees of that call. A value it can read some other way (a
//! global) leaves by that escape. The throws here are an implicit one (`+o`
//! runs `o.valueOf`, which throws a `Thr`) and one from a callback a native
//! calls (`Array.prototype.map`, a declared effect). The model attributed
//! both to no region, so with the interpreter running every one of them
//! left (`t.code` unproven). Each fixture runs interpreted code from an
//! indirect eval (global scope only). The program-only tests also run the
//! negative control (`sabotage = "throwext"`, the rule off) and assert it
//! fails there; the others assert the value still leaves with the rule on.

use super::*;

fn verdict(body: &str, on: bool) -> Verdict {
    let src = format!(
        r#"
        class Thr {{ code = 4; }}
        const o: any = {{ valueOf() {{ throw new Thr(); }} }};
        function calc() {{ return +o; }}
        {body}
        function run(s: string) {{ return (0, eval)(s); }}
        run(process.argv[2] ?? "1");
        const t = new Thr();
        console.log(t.code);
        "#
    );
    let mut cfg = FactsConfig {
        dynamic_code: Some("E14 test: indirect eval".into()),
        ..Default::default()
    };
    if !on {
        cfg.sabotage = Some("throwext".into());
    }
    site(&facts_with(&src, cfg), "code").verdict.clone()
}

fn proven(v: &Verdict) -> bool {
    !matches!(v, Verdict::No(_))
}

/// node: prints `caught` then `4`. `calc` runs only in a program call chain:
/// interpreted code is never below the throw, so `Thr` stays the program's.
#[test]
fn a_throw_in_a_program_only_chain_stays_precise() {
    let body = r#"try { calc(); } catch (e) { console.log("caught"); }"#;
    let v = verdict(body, true);
    assert!(proven(&v), "rule on: {v:?}");
    let v = verdict(body, false);
    assert!(!proven(&v), "sabotage throwext should fail: {v:?}");
}

/// node: prints `4`. `outer` is a program field of `Math`, which interpreted
/// code reads and may call (rule R1): `calc` then throws inside a call
/// interpreted code made, two compiled frames up, and it can catch the `Thr`.
#[test]
fn a_throw_below_a_call_interpreted_code_made_still_escapes() {
    let body = r#"function outer() { return calc(); } (Math as any).outer = outer;"#;
    let v = verdict(body, true);
    assert!(!proven(&v), "rule on: {v:?}");
}

/// node: prints `4`. The program catches the `Thr` itself and stores it into
/// a global, which interpreted code reads (E20): it leaves by that store.
#[test]
fn a_thrown_value_stored_into_a_global_stays_escaped() {
    let body = r#"try { calc(); } catch (e) { (globalThis as any).last = e; }"#;
    let v = verdict(body, true);
    assert!(!proven(&v), "rule on: {v:?}");
}

/// node: prints `caught` then `4`. `Array.prototype.map` calls its callback
/// during its own call (its declared effect says nothing of when): the `Thr`
/// the callback throws completes in the program's `try`, and interpreted
/// code is below no frame of it.
#[test]
fn a_native_callback_throw_in_a_program_only_chain_stays_precise() {
    let body = r#"try { [1, 2].map((n) => { if (n > 1) throw new Thr(); return n; }); } catch (e) { console.log("caught"); }"#;
    let v = verdict(body, true);
    assert!(proven(&v), "rule on: {v:?}");
    let v = verdict(body, false);
    assert!(!proven(&v), "sabotage throwext should fail: {v:?}");
}

/// node: prints `4`. The same callback below a function interpreted code
/// calls (`Math.each`, rule R1): its `Thr` reaches interpreted code.
#[test]
fn a_native_callback_throw_below_interpreted_code_still_escapes() {
    let body = r#"function each() { return [1, 2].map((n) => { if (n > 1) throw new Thr(); return n; }); } (Math as any).each = each;"#;
    let v = verdict(body, true);
    assert!(!proven(&v), "rule on: {v:?}");
}
