//! R-INTERP-NS (owner 2026-12-13): interpreted code replaces, deletes and
//! redefines no namespace member (the runtime refuses it with a TypeError),
//! so a namespace member call stays proven the original builtin beside
//! reachable interpreted code. `console` keeps today's treatment (CWN Q2):
//! interpreted code may patch it (`(0, eval)("console.log = f")`), so its
//! call keeps the generic arm. A compiled write of a member is modelled as
//! before.

use super::*;

fn solve(src: &str, dynamic_code: bool) -> ProgramFacts {
    solve_linked(src, dynamic_code, false)
}

/// `linked`: the interpreter is linked (`dynamic_code_reach.globals`) with no
/// eval site, so interpreted code becomes reachable only once the solve finds
/// a call of unknown code.
fn solve_linked(src: &str, dynamic_code: bool, linked: bool) -> ProgramFacts {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut set = perry_hir::PatchedBuiltins::new();
    perry_hir::scan_patched_builtins(&ast, &mut set);
    set.namespace_pairs = true;
    perry_hir::set_patched_builtins(std::sync::Arc::new(set));
    let hir = perry_hir::lower_module(&ast, "t", "t.ts");
    perry_hir::clear_patched_builtins();
    let hir = hir.expect("lowers");
    let cfg = FactsConfig {
        namespace_pairs: true,
        dynamic_code_reach: perry_hir::dynamic_code::DynamicCodeReach {
            globals: linked,
            ..Default::default()
        },
        dynamic_code: dynamic_code.then(|| "E14 test: eval reached as a value".into()),
        ..Default::default()
    };
    compute(&[("t.ts".into(), &hir)], &cfg)
}

/// The offsets the driver lowers to the intrinsic arm.
fn native_offsets(pf: &ProgramFacts) -> Vec<u32> {
    crate::native_member_calls_of(pf, 0, true)
        .into_iter()
        .collect()
}

fn calls<'a>(pf: &'a ProgramFacts, key: &str) -> Vec<&'a crate::SiteFacts> {
    let v: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.is_call && s.key == key)
        .collect();
    assert!(!v.is_empty(), "missing {key}\n{}", pf.dump_text());
    v
}

const PAIRS: [(&str, &str); 3] = [
    (
        "log",
        "console.log('hi'); (0, eval)(process.argv[2] || '1');",
    ),
    (
        "stringify",
        "JSON.stringify({a: 1}); (0, eval)(process.argv[2] || '1');",
    ),
    ("abs", "Math.abs(-1); (0, eval)(process.argv[2] || '1');"),
];

fn generic(s: &crate::SiteFacts, offsets: &[u32]) -> bool {
    s.verdict != Verdict::NativeMember
        && !s.builtin_dispatch_certified()
        && !offsets.contains(&s.byte_offset)
}

#[test]
fn reachable_interpreted_code_replaces_no_namespace_member_but_console() {
    for (key, src) in PAIRS {
        let pf = solve(src, true);
        assert!(pf.interp.is_some(), "{src}\n{}", pf.dump_text());
        let offsets = native_offsets(&pf);
        for s in calls(&pf, key) {
            if key == "log" {
                assert!(
                    generic(s, &offsets),
                    "{src}: {:?}\n{}",
                    s.verdict,
                    pf.dump_text()
                );
            } else {
                assert!(
                    offsets.contains(&s.byte_offset),
                    "{src}: {:?}\n{}",
                    s.verdict,
                    pf.dump_text()
                );
            }
        }
    }
}

#[test]
fn without_interpreted_code_a_namespace_member_stays_proven() {
    for (key, src) in PAIRS {
        let src = src.replace("(0, eval)(process.argv[2] || '1');", "");
        let pf = solve(&src, false);
        let offsets = native_offsets(&pf);
        for s in calls(&pf, key) {
            assert!(
                offsets.contains(&s.byte_offset),
                "{src}: {:?}\n{}",
                s.verdict,
                pf.dump_text()
            );
        }
    }
}

/// Control: a COMPILED write of the member (`JSON.stringify = g`) is the
/// program's own and is modelled: the call keeps the generic arm, with or
/// without interpreted code.
#[test]
fn a_compiled_member_write_keeps_the_generic_call() {
    for eval in ["(0, eval)(process.argv[2] || '1');", ""] {
        let src = format!(
            "const g = (v: any) => 'g'; (JSON as any).stringify = g; JSON.stringify({{a: 1}}); {eval}"
        );
        let pf = solve(&src, !eval.is_empty());
        let offsets = native_offsets(&pf);
        for s in calls(&pf, "stringify") {
            assert!(
                generic(s, &offsets),
                "{src}: {:?}\n{}",
                s.verdict,
                pf.dump_text()
            );
        }
    }
}

/// A member interpreted code may ADD (`Math.foo = f` from eval) is a program
/// key: a compiled call of it is no native member call.
#[test]
fn a_member_interpreted_code_may_add_stays_unproven() {
    let src = "(0, eval)(process.argv[2] || '1'); (Math as any).insAdded(1);";
    let pf = solve(src, true);
    let offsets = native_offsets(&pf);
    for s in calls(&pf, "insAdded") {
        assert!(
            generic(s, &offsets),
            "{src}: {:?}\n{}",
            s.verdict,
            pf.dump_text()
        );
    }
}

/// The F2 shape (STORLADDER1 fx/b2.mjs): a Function-constructor body from the
/// environment beside namespace calls; every namespace call stays proven.
#[test]
fn function_constructor_beside_namespace_calls_stays_proven() {
    let src = "const f = new Function('a', process.env.BODY || 'return a + 1');
        class A { x: number; y: number[]; constructor() { this.x = 1; this.y = [1, 2]; } }
        const a = new A();
        console.log(JSON.stringify({ x: a.x }), Object.keys(a).length, Math.max(a.x, 2));
        console.log(f(2));";
    let pf = solve(src, true);
    assert!(pf.interp.is_some(), "{}", pf.dump_text());
    let offsets = native_offsets(&pf);
    for key in ["stringify", "keys", "max"] {
        for s in calls(&pf, key) {
            assert!(
                offsets.contains(&s.byte_offset),
                "{key}: {:?}\n{}",
                s.verdict,
                pf.dump_text()
            );
        }
    }
}

/// What a namespace member call returns: the field `n` of `C` keeps it.
fn result_is_top(call: &str, with_interp: bool) -> bool {
    let eval = if with_interp {
        "(0, eval)(process.argv[2] || '1');"
    } else {
        ""
    };
    let src = format!(
        "class C {{ n: any; constructor() {{ this.n = 0; }} }}
        const c = new C();
        {eval}
        c.n = {call};
        console.log(c.n);"
    );
    let pf = solve(&src, with_interp);
    field(tmpl(&pf, "C"), "n").kind.top
}

/// A call of unknown code after the pair call makes interpreted code
/// reachable (`top_calls`) without any interpreter site: a queued `console`
/// pair call then gets its unknown result; a `JSON` one keeps its own.
#[test]
fn a_later_call_of_unknown_code_makes_only_a_console_pair_result_unknown() {
    let body = |call: &str, tail: &str| {
        format!(
            "declare function unknown(): any;
            class C {{ n: any; constructor() {{ this.n = 0; }} }}
            const c = new C();
            c.n = {call};
            {tail}
            console.log(c.n);"
        )
    };
    let field_top = |src: String| {
        let pf = solve_linked(&src, false, true);
        field(tmpl(&pf, "C"), "n").kind.top
    };
    assert!(field_top(body("console.error('x')", "unknown()();")));
    assert!(!field_top(body("console.error('x')", "")));
    assert!(!field_top(body("JSON.stringify({})", "unknown()();")));
}

#[test]
fn reachable_interpreted_code_keeps_a_namespace_members_result() {
    for call in ["JSON.stringify({})", "Math.abs(-1)"] {
        assert!(!result_is_top(call, true), "{call}");
        assert!(!result_is_top(call, false), "{call}");
    }
}
