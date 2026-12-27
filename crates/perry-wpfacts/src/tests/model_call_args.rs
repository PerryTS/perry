//! A callback has its own argument list. Inspect entry nodes before
//! defaulting and body observations separately, including synthetic callees.
use super::*;
use crate::model::{ArgList, CallSite, FuncInfo, Model, Node, TOP, ThisArg, prim};

fn solved(src: &str) -> Model {
    solve_with_summaries(src, true)
}

fn solve_with_summaries(src: &str, summaries: bool) -> Model {
    let ast = perry_parser::parse_typescript(src, "t.ts").unwrap();
    let hir = foreign_code(perry_hir::lower_module(&ast, "t", "t.ts").unwrap());
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &hir)], false, false);
    g.m.max_work = 50_000_000;
    g.m.reach_thenable = true;
    g.m.reach_spread_args = true;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    if !summaries {
        for f in &mut g.m.funcs {
            f.no_summary = true;
        }
    }
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.work_exceeded());
    g.m
}

fn function<'a>(m: &'a Model, name: &str) -> &'a FuncInfo {
    m.funcs
        .iter()
        .find(|f| f.name.ends_with(&format!(":{name}")) || f.name == name)
        .unwrap_or_else(|| {
            panic!(
                "missing {name}: {:?}",
                m.funcs.iter().map(|f| &f.name).collect::<Vec<_>>()
            )
        })
}

fn param<'a>(m: &'a Model, name: &str, index: usize) -> &'a Node {
    &m.nodes[function(m, name).params[index] as usize]
}

fn undefined(n: &Node) {
    assert_eq!(n.prim, prim::UNDEF, "tokens {:?}", n.pts);
    assert!(n.pts.is_empty(), "{:?}", n.pts);
}

fn one_object(n: &Node, prims: u16) {
    assert_eq!(n.prim, prims, "{:?}", n.pts);
    assert!(!n.pts.contains_tok(TOP));
    assert_eq!(n.pts.len(), 1);
}

#[test]
fn timer_resolver_entry() {
    for call in [
        "setTimeout(r,1)",
        "setInterval(r,1)",
        "setImmediate(r)",
        "queueMicrotask(r, {})",
        "process.nextTick(r)",
    ] {
        let m = solved(&format!("new Promise(r => {call});"));
        undefined(param(&m, "<resolver>", 0));
        assert!(
            m.calls.iter().enumerate().any(|(id, c)| {
                let id = id as u32;
                if call.starts_with("set") && !m.chain_root.contains_key(&id) {
                    return false;
                }
                c.arg_list == ArgList::Complete
                    && c.args.is_empty()
                    && m.bind_done
                        .contains(&(id, function(&m, "<resolver>").token, u32::MAX - 1))
            }),
            "{call}"
        );
    }
    for call in [
        "setTimeout(r,1,{tag:7})",
        "setInterval(r,1,{tag:7})",
        "setImmediate(r,{tag:7})",
        "process.nextTick(r,{tag:7})",
    ] {
        let m = solved(&format!("new Promise(r => {call});"));
        one_object(param(&m, "<resolver>", 0), 0);
    }
}

#[test]
fn callback_entry_default_body_and_join_order() {
    for calls in ["f({},4); setImmediate(f);", "setImmediate(f); f({},4);"] {
        let src = format!(
            r#"
            class Body {{ value: any; constructor(x: any) {{ this.value=x; }} }}
            function f(x: any = 9, ...tail: any[]) {{
                new Body(x); console.log(arguments.length,tail.length);
            }}
            {calls}"#
        );
        let m = solved(&src);
        one_object(param(&m, "f", 0), prim::UNDEF);
        let pf = facts(&src);
        let k = &field(tmpl(&pf, "Body"), "value").kind;
        assert!(!k.top && k.prims == prim::NUM && k.objs.len() == 1, "{k:?}");
    }
}

#[test]
fn timer_forwards_the_last_actual_only_then_undefined() {
    for call in [
        "setTimeout(f, 2, 1, {})",
        "setInterval(f, 2, 1, {})",
        "setImmediate(f, 1, {})",
        "setImmediate(f.bind(null, 1), {})",
        "setImmediate(f.call.bind(f), null, 1, {})",
    ] {
        let m = solved(&format!(
            "function f(a:any,b:any,c:any) {{console.log(a,b,c,arguments.length)}} {call};"
        ));
        assert_eq!(param(&m, "f", 0).prim, prim::NUM, "{call}");
        one_object(param(&m, "f", 1), 0);
        undefined(param(&m, "f", 2));
    }
}

#[test]
fn projected_and_undeclared_positions_remain_open() {
    {
        let (src, last) = (r#"parse("[1]", f)"#, 2);
        let m = solve_with_summaries(
            &format!(
                "const parse = JSON.parse; function f(a,b,c,d,e,g,h) {{console.log(arguments.length,c,h); return b;}} console.log({src});"
            ),
            false,
        );
        let fun = function(&m, "f");
        let p = param(&m, "f", last);
        assert!(
            m.calls
                .iter()
                .enumerate()
                .any(|(i, c)| c.arg_list == ArgList::Unstated
                    && c.args.len() <= last
                    && m.chain_root.contains_key(&(i as u32))
                    && m.bind_done.contains(&(i as u32, fun.token, u32::MAX - 1))),
            "{src}"
        );
        assert!(p.pts.contains_tok(TOP), "{src}");
        assert_eq!(p.prim, prim::ALL);
    }
}

/// A RegExp replace passes (matched, ...captures, position, S, namedCaptures?)
/// (ECMA-262 22.2.6.11 steps 14.i-14.k). The positions are stated, so the
/// seventh parameter is not the unknown value: it holds the groups object, a
/// String or undefined.
#[test]
fn a_replacer_position_past_the_fifth_holds_what_the_match_passes() {
    let m = solve_with_summaries(
        r#"function f(a,b,c,d,e,g,h) {console.log(arguments.length,c,h); return b;} console.log("abc".replace(/(a)(b)(?<c>c)/, f));"#,
        false,
    );
    let p = param(&m, "f", 6);
    assert!(!p.pts.contains_tok(TOP), "{:?}", p.pts);
    assert!(!p.pts.is_empty(), "no groups object");
    let want = prim::STR | prim::UNDEF;
    assert_eq!(p.prim & want, want, "{:#x}", p.prim);
}

#[test]
fn nested_iterator_and_callback_lists_are_independent() {
    let m = solved(
        r#"
        function pull(x:any) { console.log(x, arguments.length); return {done:true}; }
        const it = { [Symbol.iterator]() { return { next: pull }; } };
        setImmediate(Array.from, it);
    "#,
    );
    undefined(param(&m, "pull", 0));
}

#[test]
fn summary_and_returned_parameter() {
    let m = solved(
        r#"
        function relay(x:any) { return x; }
        function schedule(f:any) { setImmediate(f); }
        schedule(relay);
        schedule(function other(x:any) { console.log(x); });
    "#,
    );
    assert!(
        m.funcs
            .iter()
            .enumerate()
            .any(|(i, f)| f.name.ends_with(":schedule") && m.summarized(i as u32))
    );
    undefined(param(&m, "relay", 0));
    undefined(&m.nodes[function(&m, "relay").ret as usize]);
}

fn empty(m: &mut Model, arg_list: ArgList) -> CallSite {
    CallSite {
        arg_list,
        ordered_spreads: vec![],
        first_arg_fixed: false,
        spread_pos: None,
        this: ThisArg::Undef,
        args: vec![],
        spread: vec![],
        ret: m.node_l("result"),
        site: m.calls.len() as u32,
        region: m.thrown,
        fwd_of: None,
    }
}

#[test]
fn same_root_and_shape_never_reuse_the_other_contract() {
    for reverse in [false, true] {
        let mut m = solved("function f(x:any) { console.log(arguments.length,x); }");
        let target = m.node_l("target");
        let t = function(&m, "f").token;
        m.add_tok(target, t);
        let parent = empty(&mut m, ArgList::Complete);
        let root = parent.site;
        m.calls.push(parent);
        let mut kinds = [ArgList::Complete, ArgList::Unstated];
        if reverse {
            kinds.reverse();
        }
        let mut ids = Vec::new();
        for list in kinds {
            let cs = empty(&mut m, list);
            let id = m.chain_call(root, 0, target, cs, |_, _, _| {});
            let child = empty(&mut m, list);
            let nested = m.chain_call(id, 0, target, child, |_, _, _| {});
            let keyed = empty(&mut m, list);
            let kid = m
                .solver_call_keyed_id(nested, (0, 0, 0), None, keyed)
                .unwrap();
            ids.push((id, nested, kid));
            m.bind_args(kid, t);
            m.solve();
            if !reverse && list == ArgList::Complete {
                undefined(param(&m, "f", 0));
            }
        }
        assert_ne!(ids[0].0, ids[1].0);
        assert_ne!(ids[0].1, ids[1].1);
        assert_ne!(ids[0].2, ids[1].2);
        let p = param(&m, "f", 0);
        assert!(p.pts.contains_tok(TOP));
        assert_eq!(p.prim, prim::ALL);
    }
}

#[test]
fn effect_operands_do_not_certify_an_undeclared_tail() {
    use perry_hir::realm_manifest::{
        RealmEffect, RealmEntry, RealmKind, RealmOperand as Op, RealmPrim, RealmSlot,
        RealmSlotRoot as Root,
    };
    use std::borrow::Cow;
    let slot = |root| RealmSlot {
        root,
        steps: Cow::Borrowed(&[]),
    };
    for (operands, construct, argc, spread) in [
        (vec![Op::Slot(slot(Root::Arg(1)))], false, 1, 0),
        (vec![Op::Slot(slot(Root::Rest(1)))], false, 2, 0),
        (vec![Op::Spread(slot(Root::Arg(2)))], false, 0, 1),
        (vec![Op::Slot(slot(Root::Arg(1)))], true, 1, 0),
        (vec![], false, 0, 0),
    ] {
        let effects = Box::leak(Box::new([RealmEffect::Calls {
            callee: slot(Root::Arg(0)),
            this: Op::Prim(Cow::Borrowed(&[RealmPrim::Undefined])),
            args: Cow::Owned(operands),
            host: false,
            if_callable: None,
            construct,
        }]));
        let entry = Box::leak(Box::new(RealmEntry {
            name: "Test.invoke",
            kind: RealmKind::Function,
            births: &[],
            module: None,
            facts: "",
            effects,
            own: &[],
            proto: None,
            value: None,
        }));
        let mut m = solved("function f(x,y,z) { console.log(z,arguments.length); }");
        let mut call = empty(&mut m, ArgList::Complete);
        let cb = m.node_l("callback");
        let t = function(&m, "f").token;
        m.add_tok(cb, t);
        call.args = vec![cb, m.node_l("first"), m.node_l("array")];
        let by = call.site;
        m.calls.push(call);
        crate::builtins::effects_for_tests::run_native(&mut m, entry, t, by);
        let made = &m.calls[by as usize + 1];
        assert_eq!((made.args.len(), made.spread.len()), (argc, spread));
        assert_eq!(made.arg_list, ArgList::Unstated);
        m.solve();
        if !construct {
            assert!(param(&m, "f", 2).pts.contains_tok(TOP));
        }
    }
}

#[test]
fn transformed_async_generator_values_stay_reachable() {
    for close in ["", "break;"] {
        let src=format!("async function* sse() {{ yield {{data:1}}; }}
            async function run() {{ for await (const {{data}} of sse()) {{ console.log(data); {close} }} }}
            run();");
        let ast = perry_parser::parse_typescript(&src, "t.ts").unwrap();
        let mut hir = perry_hir::lower_module(&ast, "t", "t.ts").unwrap();
        perry_transform::transform_generators(&mut hir);
        let pf = compute(&[("t.ts".into(), &hir)], &FactsConfig::default());
        for key in ["done", "value", "data"] {
            let sites: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
            assert!(!sites.is_empty(), "{key}");
            assert!(
                sites.iter().all(|s| !matches!(s.verdict, Verdict::Dead)),
                "{key}"
            );
        }
    }
}

#[test]
fn same_made_root_with_and_without_chain() {
    for reverse in [false, true] {
        let mut m = solved("function f(x:any) { console.log(x, arguments.length); }");
        let parent = empty(&mut m, ArgList::Complete);
        let root = parent.site;
        m.calls.push(parent);
        let bare = empty(&mut m, ArgList::Complete);
        let bare = m.solver_call(root, bare);
        let target = m.node_l("target");
        let cs = empty(&mut m, ArgList::Complete);
        let chain = m.chain_call(root, 0, target, cs, |_, _, _| {});
        assert_eq!(m.made_root[&bare], m.made_root[&chain]);
        let mut parents = [bare, chain];
        if reverse {
            parents.reverse();
        }
        let t = function(&m, "f").token;
        for by in parents {
            let cs = empty(&mut m, ArgList::Unstated);
            let id = m.solver_call_keyed_id(by, (0, 0, 0), None, cs).unwrap();
            assert_eq!(m.chain_root.contains_key(&id), by == chain);
            m.bind_args(id, t);
            m.solve();
        }
        assert!(param(&m, "f", 0).pts.contains_tok(TOP));
    }
}

#[test]
fn bound_and_unknown_tails_do_not_close_at_a_timer() {
    for src in [
        "setImmediate(f, ...xs);",
        "setImmediate(f.bind(null, ...xs));",
        "setImmediate(f.bind(null, 1).bind(null, ...xs));",
        "Reflect.apply(f, null, xs);",
        "f.apply(null, xs);",
    ] {
        let m = solved(&format!(
            "import {{ xs }} from 'outside';
            function f(first:any,later:any) {{console.log(arguments.length,later);}} {src}"
        ));
        assert!(param(&m, "f", 1).pts.contains_tok(TOP), "{src}");
    }
}

#[test]
fn fixed_and_forwarded_timer_calls_have_distinct_ends() {
    let m = solved(
        r#"
        function first(x:any) { console.log(arguments.length,x); }
        function second(x:any) { console.log(arguments.length,x); }
        const target = Math.random() ? first : second;
        setImmediate(target);
        target({});
    "#,
    );
    for name in ["first", "second"] {
        one_object(param(&m, name, 0), prim::UNDEF);
    }
}

#[test]
fn protocol_arguments_end_after_the_last_operand() {
    for (n, call) in [
        (0, "new Promise(r => r(1)).finally(f)"),
        (1, "new Promise(r => r(1)).then(f)"),
        (1, "new Promise((r,j) => j(1)).catch(f)"),
        (2, "new Promise(f)"),
        (2, "new Promise(r => r({then:f}))"),
        (2, "Object.groupBy([1],f)"),
        (3, "new Map([[1,2]]).forEach(f)"),
        (3, "new Set([1]).forEach(f)"),
        (3, "new URLSearchParams('a=b').forEach(f)"),
        (0, "process.stdout.write('x',f)"),
        (0, "process.stderr.write('x',f)"),
    ] {
        let m = solve_with_summaries(
            &format!("function f(a,b,c,d) {{console.log(arguments.length,a,b,c,d);}} {call};"),
            false,
        );
        let fun = function(&m, "f");
        let args: Vec<_> = m
            .calls
            .iter()
            .enumerate()
            .filter(|(i, _)| m.bind_done.contains(&(*i as u32, fun.token, u32::MAX - 1)))
            .map(|(_, c)| (c.arg_list, c.args.len()))
            .collect();
        assert!(args.contains(&(ArgList::Complete, n)), "{call} {args:?}");
        undefined(param(&m, "f", n));
    }
}

#[test]
fn incomplete_forward_into_a_timer_does_not_close_the_suffix() {
    use crate::model::{BuiltinNs, Cons, Key, TokKind};
    for list in [ArgList::Unstated, ArgList::Projected] {
        let mut m = solve_with_summaries("function f(x) { console.log(x); }", false);
        let cb = m.node_l("callback");
        let token = function(&m, "f").token;
        m.add_tok(cb, token);
        let mut timer = empty(&mut m, list);
        timer.args = vec![cb, m.node_l("delay")];
        let call = timer.site;
        m.calls.push(timer);
        let global = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
        let key = Key::Named(m.atom("setTimeout"));
        let recv = m.node_l("global");
        m.apply(recv, &Cons::MCall { key, call }, &[global], 0);
        m.solve();
        let p = param(&m, "f", 0);
        assert!(p.pts.contains_tok(TOP));
        assert_eq!(p.prim, prim::ALL);
    }
}

#[test]
fn projecting_a_fixed_list_revokes_its_end() {
    let mut m = solved("");
    let mut call = empty(&mut m, ArgList::Complete);
    let id = call.site;
    m.calls.push(call.clone());
    call.args.push(m.node_l("one"));
    m.finite_arity = Some(0);
    let projected = m.finite_call_list(id, call);
    assert_eq!(projected.arg_list, ArgList::Projected);
    assert_eq!(projected.spread.len(), 1);
}
