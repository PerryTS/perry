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

/// The solved model of `src`.
fn solved(src: &str) -> crate::model::Model {
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.work_exceeded(), "the solve finishes");
    g.m
}

/// Nodes a run made for its call of program code that nothing reads: no
/// edge or rule leaves the node, and no call has it as its result.
fn unread_results(m: &crate::model::Model) -> Vec<&'static str> {
    let results: std::collections::HashSet<_> = m.calls.iter().map(|c| c.ret).collect();
    (0..m.nodes.len())
        .filter(|&n| {
            let l = m.labels[n];
            (l.ends_with("-ret") || l.ends_with("-result") || l.ends_with("handler result"))
                && m.nodes[n].succ.is_empty()
                && m.nodes[n].cons.is_empty()
                && !results.contains(&(n as u32))
        })
        .map(|n| m.labels[n])
        .collect()
}

/// `n` runs of `body` (`x`: the run's own receiver) under one program call:
/// each run's native is called back by a native, so all share one call.
fn runs(n: usize, body: &str) -> String {
    let mut s = String::from("const f: any = (v: any) => v; const xs: any[] = [];\n");
    for i in 0..n {
        s.push_str(&format!("xs.push([{i}, {{ k{i}: {i} }}]);\n"));
    }
    s.push_str(body);
    s
}

/// The runs that join a call make no result node of their own for it.
#[test]
fn a_joining_run_makes_no_result_node() {
    for (what, body) in [
        ("toLocaleString", "console.log(xs.toLocaleString());"),
        (
            "array forEach",
            "const each: any = Function.prototype.call.bind(Array.prototype.forEach);
             xs.forEach((x) => each(x, f)); [[f]].forEach(each); xs.forEach([].forEach as any, xs);",
        ),
        (
            "forEach of a Set, an iterator and a typed array",
            "const st: any = new Set(xs); const g: any = st.forEach.bind(st, f); xs.forEach(g);
             const it: any = xs.values(); const h: any = it.forEach.bind(it, f); xs.forEach(h);
             const ta: any = new Uint8Array(3); xs.forEach(ta.forEach.bind(ta, f));",
        ),
        (
            "promise jobs and timers",
            "const th: any = { then(r: any) { r(1); } };
             const ps: any[] = [th, { then: f }, Promise.resolve(th)];
             Promise.all(ps); ps.map(Promise.resolve.bind(Promise) as any);
             ps.forEach(setTimeout as any); setTimeout(setTimeout as any, 0, f);",
        ),
        (
            "emitter",
            "const ee: any = new (require('events').EventEmitter)(); ee.on('a', f);
             xs.forEach(ee.emit.bind(ee, 'a'));",
        ),
    ] {
        let m = solved(&runs(6, body));
        let unread = unread_results(&m);
        assert!(unread.is_empty(), "{what}: {unread:?}");
    }
}

/// Whether the body of `hit` runs in `src`.
fn hit_runs(src: &str) -> bool {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &FactsConfig::default());
    assert!(pf.body_reach.complete, "activated");
    let id = hir.functions.iter().find(|f| f.name == "hit").unwrap().id;
    pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id)
}

/// The conversion of a returned object still runs: an array's element and a
/// typed array's (ECMA-262 23.2.3.31 runs the same steps). node: `hit` runs.
#[test]
fn the_shared_result_is_converted() {
    let returns = "const r: any = { toString() { return hit(); } };
        function hit() { return \"x\"; }";
    assert!(hit_runs(&format!(
        "{returns} const a: any = [{{ toLocaleString() {{ return r; }} }}];
         console.log(a.toLocaleString());"
    )));
    assert!(hit_runs(&format!(
        "{returns} (Number.prototype as any).toLocaleString = function () {{ return r; }};
         const a: any = new Uint8Array(2); console.log(a.toLocaleString());"
    )));
}

/// The arguments the native hands on reach the shared call's own nodes, of
/// every run. node: prints `7` twice.
#[test]
fn the_shared_arguments_come_from_every_run() {
    let pf = facts(
        "class L { loc = 7; }
         const o: any = { toLocaleString(l: any) { return String(l.loc); } };
         const one: any = [o], two: any = [[o]];
         console.log(one.toLocaleString(new L()), two.toLocaleString(new L()));",
    );
    assert!(
        !matches!(site(&pf, "loc").verdict, Verdict::No(_)),
        "{}",
        pf.dump_text()
    );
}

/// A method that hands its receiver to no callback makes no relay for it.
#[test]
fn only_a_callback_method_relays_its_receiver() {
    let relays = |body: &str| {
        let m = solved(&format!("const a: any = [3, 1, 2]; console.log({body});"));
        m.labels.iter().filter(|l| **l == "arr-recv").count()
    };
    for body in [
        "a.toLocaleString()",
        "a.pop()",
        "a.at(0)",
        "a.lastIndexOf(1)",
    ] {
        assert_eq!(relays(body), 0, "{body}");
    }
    assert!(relays("a.forEach((v: any, i: any, all: any) => console.log(all))") > 0);
}

#[test]
fn nested_native_frames_restore_the_enclosing_builtin() {
    let mut m = crate::model::Model::default();
    m.native_frame(1, Some(2), |m| {
        m.native_frame(3, Some(4), |m| {
            assert_eq!(m.cur_native_callee, Some((3, 4)));
        });
        assert_eq!(m.cur_native_call, Some(1));
        assert_eq!(m.cur_native_callee, Some((1, 2)));
        m.native_frame(1, None, |m| {
            assert_eq!(m.cur_native_callee, Some((1, 2)));
        });
    });
    assert_eq!(m.cur_native_call, None);
    assert_eq!(m.cur_native_callee, None);
}
