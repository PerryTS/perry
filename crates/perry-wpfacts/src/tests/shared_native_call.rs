//! A native's own call that several runs share (`Model::chain_call`) runs
//! for each of them. What a run neither reads nor writes on it gets no node
//! of the run's own, and what the native does with the shared result
//! completes in every run (ECMA-262 7.4, 14.15.3; ECMA-402 19.5.1:
//! `? ToString(? Invoke(nextElement, "toLocaleString", ..))`).

use super::*;

/// The class `Thr` thrown by the conversion of what an element's
/// `toLocaleString` returns.
const THROWS: &str = r#"
    class Thr { code = 4; }
    const bad: any = {
        valueOf() { throw new Thr(); },
        toString() { throw new Thr(); },
    };
    const o: any = { toLocaleString() { return bad; } };
"#;

/// Whether `t.code` is proven with `Thr` thrown in `body` and interpreted
/// code (an indirect eval) in the program.
fn code_proven(body: &str) -> bool {
    let src = format!(
        r#"
        {THROWS}
        // Arrays a native's own call makes: their conversions share one root.
        const copy: any = Function.prototype.call.bind((Array.prototype as any).toReversed);
        const a: any = ([[o]] as any[]).map(copy)[0];
        const b: any = ([[o]] as any[]).map(copy)[0];
        a.toString = Array.prototype.toLocaleString;
        b.toString = Array.prototype.toLocaleString;
        {body}
        function run(s: string) {{ return (0, eval)(s); }}
        run(process.argv[2] ?? "1");
        const t = new Thr();
        console.log(t.code);
        "#
    );
    let cfg = FactsConfig {
        dynamic_code: Some("test: indirect eval".into()),
        ..Default::default()
    };
    !matches!(site(&facts_with(&src, cfg), "code").verdict, Verdict::No(_))
}

/// node: prints `caught` twice, then `4`. Interpreted code is below neither
/// conversion.
#[test]
fn a_shared_conversion_in_program_chains_stays_precise() {
    assert!(code_proven(
        r#"try { console.log(String(a)); } catch (e) { console.log("caught"); }
           try { console.log(String(b)); } catch (e) { console.log("caught"); }"#
    ));
}

/// node: prints `caught`, then `4`. Interpreted code may call `Math.outer`:
/// the conversion of `b` then throws below it. The conversion of `a`, which
/// the program alone runs, shares the native's call and comes first.
#[test]
fn a_shared_conversion_throws_into_every_run() {
    assert!(!code_proven(
        r#"try { console.log(String(a)); } catch (e) { console.log("caught"); }
           (Math as any).outer = function () { return String(b); };"#
    ));
}
