//! Rule R-CASE-ENDS: a clause of a `switch` hands control to the next one
//! only when its body can complete normally (ECMA-262 14.12.2, 14.2.2), and
//! the one answer to that question (`narrow::may_complete`).
use super::*;
use crate::r#gen::narrow::may_complete;
use perry_hir::Stmt;

/// The body of the clause `case 1` in `f`, inside `M: for (..)`.
fn clause(body: &str) -> Vec<Stmt> {
    fn find(ss: &[Stmt]) -> Option<Vec<Stmt>> {
        ss.iter().find_map(|s| match s {
            Stmt::Switch { cases, .. } => Some(cases[0].body.clone()),
            Stmt::For { body, .. } => find(body),
            Stmt::Labeled { body, .. } => find(std::slice::from_ref(body)),
            _ => None,
        })
    }
    let src = format!(
        "function f(a: any, b: any): any {{
           M: for (let i = 0; i < a; i++) {{ switch (b) {{ case 1: {body}\n case 2: return 2; }} }}
         }}
         console.log(f(1, 2));"
    );
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let f = hir.functions.iter().find(|f| f.name == "f").expect("f");
    find(&f.body).expect("a switch")
}

#[test]
fn a_statement_list_ends_as_its_structure_says() {
    // (clause body, whether it can reach its end)
    let table = [
        ("", true),
        ("a = 2;", true),
        ("return 1;", false),
        ("throw a;", false),
        ("break;", false),
        ("continue;", false),
        ("break M;", false),
        ("continue M;", false),
        // A block ends as its list.
        ("{ return 1; }", false),
        ("{ { a = 2; break; } }", false),
        ("{ a = 2; }", true),
        ("{ if (a) return 1; }", true),
        ("{ return 1; } a = 2;", false),
        // `if`: both arms.
        ("if (a) { return 1; } else { throw b; }", false),
        ("if (a) { return 1; } else if (b) { break; }", true),
        ("if (a) return 1; throw b;", false),
        // A label takes its own `break`.
        ("L: { break L; }", true),
        ("L: { if (a) break L; return 1; }", true),
        ("L: { if (a) break M; return 1; }", false),
        ("L: { return 1; }", false),
        // `try`: the block and the catch; an abrupt `finally` wins.
        ("try { return 1; } catch (e) { throw e; }", false),
        ("try { return 1; } catch (e) { a = 2; }", true),
        ("try { a = 2; } catch (e) { return 1; }", true),
        ("try { return 1; } finally { a = 2; }", false),
        ("try { a = 2; } finally { return 1; }", false),
        ("try { return 1; } catch (e) { } finally { break; }", false),
        ("L: try { return 1; } finally { break L; }", true),
        ("L: try { break L; } finally { return 1; }", false),
        // Loops: only an endless one without a `break` of its own.
        ("for (;;) { break; }", true),
        ("for (;;) { if (a) return 1; }", false),
        ("for (;;) { continue; }", false),
        ("while (true) { a = 2; }", false),
        ("while (a) { return 1; }", true),
        ("do { a = 2; } while (true);", false),
        ("do { continue; } while (false);", true),
        ("do { if (a) return 1; } while (b);", true),
        ("do { return 1; } while (b);", false),
        ("L: { break; }", false),
        ("L: { for (;;) { if (a) break L; } }", true),
        ("for (;;) { for (;;) { break; } }", false),
        ("L: for (;;) { for (;;) { break L; } }", true),
        ("L: for (;;) { for (;;) { continue L; } }", false),
        ("for (;;) { switch (a) { case 1: break; } }", false),
        ("for (;;) { switch (a) { case 1: break M; } }", false),
        // A nested `switch`: a `default`, no `break`, and its last clause.
        ("switch (a) { case 1: return 1; default: return 2; }", false),
        ("switch (a) { default: return 2; case 1: a = 2; }", true),
        ("switch (a) { default: a = 2; case 1: return 1; }", false),
        ("switch (a) { case 1: return 1; }", true),
        ("switch (a) { case 1: break; default: return 2; }", true),
        ("switch (a) { case 1: { break; } default: return 2; }", true),
        ("switch (a) { case 1: continue; default: return 2; }", false),
    ];
    let wrong: Vec<_> = table
        .iter()
        .filter(|(b, want)| may_complete(&clause(b)) != *want)
        .collect();
    assert!(wrong.is_empty(), "{wrong:?}");
}

fn reads(src: &str, cfg: FactsConfig) -> Vec<Vec<String>> {
    let pf = facts_with(src, cfg);
    let mut v: Vec<Vec<String>> = pf
        .sites
        .iter()
        .filter(|s| s.key == "p" && !s.is_call)
        .map(|s| {
            let mut r: Vec<String> = s
                .receivers
                .iter()
                .map(|r| r.rsplit(':').next().unwrap_or(r).to_string())
                .collect();
            r.sort();
            r.dedup();
            r
        })
        .collect();
    v.sort();
    v
}

/// `get("a")` enters `case "a"`, whose body is `body`; the next clause
/// answers with a `B`.
fn get(body: &str) -> String {
    format!(
        "class A {{ p = 1; }}
         class B {{ p = 2; }}
         const a = new A();
         function get(t: string, q: number): any {{
           switch (t) {{ case 'a': {body}\n case 'b': return new B(); default: return new B(); }}
         }}
         console.log(get('a', process.argv.length).p);"
    )
}

#[test]
fn a_clause_that_leaves_in_a_block_does_not_run_the_next() {
    for body in [
        "return a;",
        "{ return a; }",
        "{ { return a; } }",
        "{ if (q > 90) { throw q; } else { return a; } }",
        "try { return a; } finally { q = 0; }",
        "{ for (;;) { if (q > 0) return a; q++; } }",
        "L: { return a; }",
    ] {
        assert_eq!(
            reads(&get(body), FactsConfig::default()),
            vec![vec!["A"]],
            "{body}"
        );
    }
}

#[test]
fn a_clause_that_may_complete_runs_the_next() {
    for body in [
        "{ if (q > 90) return a; }",
        "{ for (;;) { break; } }",
        "L: { if (q > 0) break L; return a; }",
        "try { if (q > 0) throw q; return a; } catch (e) { }",
        "",
    ] {
        let v = reads(&get(body), FactsConfig::default());
        assert!(v[0].contains(&"B".to_string()), "{body}: {v:?}");
    }
}

fn sabotaged(src: &str, name: &str) -> Vec<Vec<String>> {
    let cfg = FactsConfig {
        sabotage: Some(name.into()),
        ..FactsConfig::default()
    };
    reads(src, cfg)
}

#[test]
fn casefalls_drops_a_real_fall_through() {
    let v = sabotaged(&get("{ if (q > 90) return a; }"), "casefalls");
    assert!(!v.iter().flatten().any(|r| r == "B"), "{v:?}");
}

/// `caseends` takes the rule away from the clauses and from the arms of an
/// `if`; what ends in a jump as its last statement still leaves.
#[test]
fn caseends_turns_the_whole_rule_off() {
    let v = sabotaged(&get("return a;"), "caseends");
    assert_eq!(v, vec![vec!["A"]]);
    let v = sabotaged(&get("{ return a; }"), "caseends");
    assert!(v[0].contains(&"B".to_string()), "{v:?}");
    let arm = "class A { p = 1; }
         function f(x: any): any { if (typeof x !== 'object') { { return 0; } } return x.p; }
         console.log(f(new A()), f('s'));";
    assert_eq!(reads(arm, FactsConfig::default()), vec![vec!["A"]]);
    let v = sabotaged(arm, "caseends");
    assert!(v[0].contains(&"string".to_string()), "{v:?}");
}

/// A clause is the same code in every form of function.
#[test]
fn the_rule_holds_in_every_form_of_function() {
    let clause = "switch (t) { case 'a': { return a; } default: return new B(); }";
    for (def, call) in [
        ("const f = function (t: string): any { BODY };", "f('a')"),
        ("const f = (t: string): any => { BODY };", "f('a')"),
        ("const o = { f(t: string): any { BODY } };", "o.f('a')"),
        ("class K { f(t: string): any { BODY } }", "new K().f('a')"),
        ("class K { static f(t: string): any { BODY } }", "K.f('a')"),
    ] {
        let src = format!(
            "class A {{ p = 1; }} class B {{ p = 2; }} const a = new A();
             {} console.log({call}.p);",
            def.replace("BODY", clause)
        );
        assert_eq!(
            reads(&src, FactsConfig::default()),
            vec![vec!["A"]],
            "{def}"
        );
    }
}
