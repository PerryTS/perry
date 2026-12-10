//! A global namespace's member that interpreted code may replace or delete
//! (`(0, eval)("console.log = f")`) is not proven the original builtin: its
//! call keeps the generic arm. Without reachable interpreted code the same
//! call is proven.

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

const PATCHES: [(&str, &str); 3] = [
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

#[test]
fn reachable_interpreted_code_may_replace_a_namespace_member() {
    for (key, src) in PATCHES {
        let pf = solve(src, true);
        assert!(pf.interp.is_some(), "{src}\n{}", pf.dump_text());
        let offsets = native_offsets(&pf);
        for s in calls(&pf, key) {
            assert!(
                s.verdict != Verdict::NativeMember
                    && !s.builtin_dispatch_certified()
                    && !offsets.contains(&s.byte_offset),
                "{src}: {:?}\n{}",
                s.verdict,
                pf.dump_text()
            );
        }
    }
}

#[test]
fn without_interpreted_code_a_namespace_member_stays_proven() {
    for (key, src) in PATCHES {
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
/// reachable (`top_calls`) without any interpreter site: the queued pair call
/// then gets its unknown result.
#[test]
fn a_later_call_of_unknown_code_makes_a_solved_pair_result_unknown() {
    let body = |tail: &str| {
        format!(
            "declare function unknown(): any;
            class C {{ n: any; constructor() {{ this.n = 0; }} }}
            const c = new C();
            c.n = JSON.stringify({{}});
            {tail}
            console.log(c.n);"
        )
    };
    let field_top = |src: String| {
        let pf = solve_linked(&src, false, true);
        field(tmpl(&pf, "C"), "n").kind.top
    };
    assert!(field_top(body("unknown()();")));
    assert!(!field_top(body("")));
}

#[test]
fn reachable_interpreted_code_may_replace_a_namespace_members_result() {
    for call in ["JSON.stringify({})", "Math.abs(-1)"] {
        assert!(result_is_top(call, true), "{call}");
        assert!(!result_is_top(call, false), "{call}");
    }
}
