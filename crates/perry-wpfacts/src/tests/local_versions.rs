//! SKINROOT1: a local read right after an assignment in the same statement
//! list holds that assignment's value. A statement after `x = e;` (or
//! `let x = e;`) in the same list is reached only by falling through that
//! statement, so until the next write of `x` on the way a read of `x` sees
//! the value `e` produced, provided no other code can write `x` meanwhile
//! (no closure captures it mutably, no hoisted box holds it:
//! `narrow::scope_locals`). three.core.js `AnimationMixer._bindAction`: the
//! local `binding` is assigned `bindingsByName[ trackName ]`, then
//! `bindings[ i ]`, then `new PropertyMixer(…)`; the argument of the second
//! `_addInactiveBinding` call is only the PropertyMixer.
use super::*;

fn one(src: &str) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    crate::compute(&[(path, &hir)], &FactsConfig::default())
}

/// The verdicts of the call sites of `go`, in source order.
fn go_calls(src: &str) -> Vec<String> {
    let pf = one(src);
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "go" && s.is_call)
        .collect();
    s.sort_by_key(|s| s.byte_offset);
    let v: Vec<String> = s.iter().map(|s| format!("{:?}", s.verdict)).collect();
    eprintln!("SKINROOT1 {v:?}");
    assert!(!v.is_empty(), "no call site of go");
    v
}

fn mono(v: &str) -> bool {
    v == "T0Mono" || v.starts_with("T0Mono(")
}

const CLASSES: &str = "const json: any = JSON.parse(process.argv[2] ?? \"{}\");\nclass M { go() { return 1; } }\nclass N { go() { return 2; } }\n";

/// The `_bindAction` shape: `reg` may be the `Object` constructor (an
/// unknown key read on `{}` may read `Object.prototype.constructor`), so
/// `reg[k]` may be `Object.create` and the other statics; `add`'s argument
/// is only ever the `M` just made.
#[test]
fn red_skinroot1_argument_after_the_last_assignment_is_its_value() {
    let src = format!(
        "{CLASSES}function add(reg: any, k: any, b: any) {{ b.go(); reg[k] = b; }}\n\
         function bind(reg: any, names: any, slots: any) {{ for (let i = 0; i < names.length; i++) {{ const k = names[i]; let b = reg[k]; if (b !== undefined) {{ slots[i] = b; }} else {{ b = slots[i]; if (b !== undefined) {{ continue; }} b = new M(); add(reg, k, b); slots[i] = b; }} }} }}\n\
         const root: any = ({{}} as any)[json.r];\n\
         bind(root === undefined ? {{}} : root, json.names, []);\n"
    );
    let v = go_calls(&src);
    assert!(mono(&v[0]), "add's argument is only the new M: {v:?}");
}

/// Straight line: the second assignment is what the read sees.
#[test]
fn red_skinroot1_straight_line_reassignment() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any = new N(); if (json.z) b.go(); b = new M(); b.go(); }}\nh();\n"
    ));
    assert!(mono(&v[1]), "after b = new M(): {v:?}");
}

/// Control: a closure that assigns the local may run between the
/// assignment and the read: every assignment reaches it.
#[test]
fn skinroot1_control_captured_local_keeps_all_assignments() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any = new M(); const f = () => {{ b = new N(); }}; f(); b = new M(); f(); b.go(); }}\nh();\n"
    ));
    assert!(!mono(&v[0]), "f may assign N after b = new M(): {v:?}");
}

/// Control: after an `if` with an assignment in each branch, both reach.
#[test]
fn skinroot1_control_join_after_if_keeps_both() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any; if (json.c) {{ b = new M(); }} else {{ b = new N(); }} b.go(); }}\nh();\n"
    ));
    assert!(!mono(&v[0]), "both branches reach the read: {v:?}");
}

/// Control: a read in a loop before the loop's assignment sees the back
/// edge's value too.
#[test]
fn skinroot1_control_loop_back_edge_reaches_the_read() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any = new M(); for (let i = 0; i < json.n; i++) {{ b.go(); b = new N(); }} }}\nh();\n"
    ));
    assert!(!mono(&v[0]), "the second iteration reads N: {v:?}");
}

/// SKINROOT3: the version nodes of an assignment are the body's own
/// (`Gen::narrow_assigned` owns them by the walked function, as
/// `Gen::stmt` owns a statement's nodes), so each summary run copies them
/// and one run's version holds only that run's value. three.core.js
/// `Color.setStyle`: the hoisted `function handleAlpha` is a `let` with a
/// closure; a shared version node gave every run of `setStyle` every run's
/// `handleAlpha` closure, each a new run of `handleAlpha` and of the
/// logging function it calls. Pinned for k = 2, 3, 4 call sites: every
/// version node belongs to a function, and no run of `handleAlpha` binds a
/// closure of another `setStyle` run. Without R-FN-BIRTH
/// (`fnbirth_off`) the calls bind the one template token and the nested
/// runs are at most the runs of `setStyle`. With it each `setStyle` run
/// makes its own `handleAlpha` object, and a call of a capture-free
/// sibling keeps its run per call site (FN-SIBLING-SITE): each object has
/// exactly one run per call site in the body (`handleAlpha(s[4])`,
/// `handleAlpha(s[5])`), so the nested runs are 2 per `setStyle` run. A
/// shared version would bind every run's object at every run's sites.
#[test]
fn skinroot3_versions_are_per_run_nodes() {
    for (off, k) in [true, false]
        .into_iter()
        .flat_map(|o| (2..=4).map(move |k| (o, k)))
    {
        let calls: String = (0..k).map(|i| format!("setStyle(json.a{i}); ")).collect();
        let src = format!(
            "const json: any = JSON.parse(process.argv[2] ?? \"{{}}\");\n\
             const out: any[] = [];\n\
             function log(...p: any[]) {{ p[0] = \"x \" + p[0]; out.push(p); }}\n\
             function setStyle(s: any) {{ function handleAlpha(x: any) {{ if (x !== undefined) log(\"alpha \" + x); }} handleAlpha(s[4]); handleAlpha(s[5]); return s; }}\n\
             for (let i = 0; i < json.n; i++) {{ {calls}}}\n"
        );
        let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
        let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
        let mut g = crate::r#gen::Gen::new(vec![("t.ts", &hir)], false, false);
        g.register_all();
        g.link_exports();
        g.walk_all();
        g.feed_parent_values();
        g.m.fnbirth_off = off;
        let versions: Vec<usize> = (0..g.m.labels.len())
            .filter(|&n| matches!(g.m.labels[n], "assigned" | "assigned-end"))
            .collect();
        let unowned = versions
            .iter()
            .filter(|&&n| g.m.node_fn[n] == crate::model::NO_FN)
            .count();
        g.m.summarize_and_replay();
        g.m.solve();
        let runs = |name: &str| {
            g.m.sum
                .insts
                .iter()
                .filter(|i| g.m.funcs[i.f as usize].name.contains(name))
                .count()
        };
        let (outer, inner) = (runs("setStyle"), runs("handleAlpha"));
        eprintln!(
            "SKINROOT3 k={k} versions={} unowned={unowned} setStyle_runs={outer} handleAlpha_runs={inner} insts={}",
            versions.len(),
            g.m.sum.insts.len()
        );
        assert!(
            !versions.is_empty(),
            "k={k}: `let handleAlpha` makes a version"
        );
        assert_eq!(
            unowned, 0,
            "k={k}: every version node is a node of its body"
        );
        if off {
            assert!(
                inner <= outer.max(1),
                "k={k} off: one handleAlpha run per setStyle run: {inner} > {outer}"
            );
            continue;
        }
        let mut per_obj: std::collections::BTreeMap<crate::model::Tok, usize> = Default::default();
        for i in g.m.sum.insts.iter() {
            if g.m.funcs[i.f as usize].name.contains("handleAlpha") {
                *per_obj.entry(i.tok).or_default() += 1;
            }
        }
        assert_eq!(
            per_obj.len(),
            outer,
            "k={k}: one handleAlpha object per setStyle run: {per_obj:?}"
        );
        assert!(
            per_obj.values().all(|&n| n == 2),
            "k={k}: each handleAlpha object runs once per call site of its own setStyle run: {per_obj:?}"
        );
    }
}

/// SKINROOT4 hole: `var b` redeclared with an initializer in a nested
/// block writes the same local (one binding per function, ECMA-262
/// 14.3.2.1): its value reaches the read after the `if`, beside the outer
/// declaration's.
#[test]
fn red_skinroot4_nested_var_redeclaration_reaches_the_read() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ var b: any = new N(); if (json.z) {{ var b: any = new M(); }} b.go(); }}\nh();\n"
    ));
    assert!(
        !mono(&v[0]),
        "the nested `var b = new M()` reaches b.go(): {v:?}"
    );
}

/// REACTSSR5 (rule IF-COMMA): `if ((x = v, test)) S else T` evaluates the
/// write before either branch (ECMA-262 14.6.2, 13.16.1), so both branches
/// read `v` until the next write of `x`, as after a statement `x = v;`.
/// react-dom-server's minified `renderElement` reuses `newProps`: the
/// Suspense arm stores a caught error in it, the host-element arm does
/// `if (((newProps = task.blockedSegment), null === newProps)) … else {
/// … try { … } finally { task.blockedSegment = newProps; } }`, which read
/// the join of every write (the error among them).
#[test]
fn red_reactssr5_comma_test_write_is_what_both_branches_read() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any = new N(); if (json.a) {{ b.go(); }} else if (((b = new M()), json.c)) {{ b.go(); }} else {{ try {{ json.d(); }} finally {{ b.go(); }} }} }}\nh();\n"
    ));
    assert!(mono(&v[1]), "the then branch reads the M: {v:?}");
    assert!(mono(&v[2]), "the else branch's finally reads the M: {v:?}");
}

/// Control: a write in the branch before the read reaches it.
#[test]
fn reactssr5_control_branch_write_after_the_comma_test_reaches_the_read() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any; if (((b = new M()), json.c)) {{ if (json.e) b = new N(); b.go(); }} }}\nh();\n"
    ));
    assert!(
        !mono(&v[0]),
        "the N written in the branch reaches b.go(): {v:?}"
    );
}

/// Control: after the `if`, a read sees every write (the comma test's and
/// the branch's).
#[test]
fn reactssr5_control_read_after_the_if_keeps_both() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any; if (((b = new M()), json.c)) {{ b = new N(); }} b.go(); }}\nh();\n"
    ));
    assert!(
        !mono(&v[0]),
        "both writes reach the read after the if: {v:?}"
    );
}

/// Control: a write that is not a leading element of the test (inside a
/// `&&`, it may not run) gives the branches no version.
#[test]
fn reactssr5_control_conditional_write_in_the_test_is_no_version() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any = new N(); if (((json.z && (b = new M())), json.c)) {{ b.go(); }} }}\nh();\n"
    ));
    assert!(!mono(&v[0]), "the write may not run: {v:?}");
}

/// REACTSSR6 (rule IF-ASSIGN): `if ((x = v)) S else T` stores `v` in `x`
/// and tests `v` before either branch (ECMA-262 14.6.2, 13.15.2), so both
/// branches read `v` until the next write of `x`, as after a statement
/// `x = v;` (the test then drops the falsy null). react-dom-server's minified `renderElement` reuses `newProps`:
/// its SuspenseList arm does `if ((newProps = getIteratorFn(type))) if
/// ((newProps = newProps.call(type))) …`, which called the join of every
/// write of `newProps` (builtin functions among them).
#[test]
fn red_reactssr6_assignment_test_write_is_what_both_branches_read() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any = new N(); if (json.a) {{ b.go(); }} else if ((b = json.q ? new M() : null)) {{ b.go(); }} }}\nh();\n"
    ));
    assert!(mono(&v[1]), "the then branch reads the M: {v:?}");
}

/// The last element of a comma test that is an assignment (IF-COMMA and
/// IF-ASSIGN together).
#[test]
fn red_reactssr6_comma_test_ending_in_an_assignment() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any = new N(); if (json.a) {{ b.go(); }} else if ((json.c, (b = new M()))) {{ b.go(); }} }}\nh();\n"
    ));
    assert!(mono(&v[1]), "the then branch reads the M: {v:?}");
}

/// Control: a write in the branch before the read reaches it.
#[test]
fn reactssr6_control_branch_write_after_the_assignment_test_reaches_the_read() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any; if ((b = new M())) {{ if (json.e) b = new N(); b.go(); }} }}\nh();\n"
    ));
    assert!(
        !mono(&v[0]),
        "the N written in the branch reaches b.go(): {v:?}"
    );
}

/// Control: after the `if`, a read sees every write (the test's and the
/// branch's).
#[test]
fn reactssr6_control_read_after_the_if_keeps_both() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any; if ((b = new M())) {{ b = new N(); }} b.go(); }}\nh();\n"
    ));
    assert!(
        !mono(&v[0]),
        "both writes reach the read after the if: {v:?}"
    );
}

/// Control: a write inside `&&` in the test may not run: no version.
#[test]
fn reactssr6_control_conditional_assignment_in_the_test_is_no_version() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any = new N(); if (json.z && (b = new M())) {{ b.go(); }} }}\nh();\n"
    ));
    assert!(!mono(&v[0]), "the write may not run: {v:?}");
}

/// REACTSSR7 (rule PARAM-ENTRY): a parameter is bound to its argument
/// before the body's first statement runs (ECMA-262 10.2.11
/// FunctionDeclarationInstantiation steps 24-26), so until the body's first
/// write of it a read sees only what the calls pass, as after a statement
/// `let p = arg;`. react-dom-server's minified `trackUsedThenable(
/// thenableState, thenable, index)` reuses all three parameters: its first
/// statement `index = thenableState[index]` read every value
/// `thenableState = thenable` later writes, and the cycle through
/// `thenable = index` filled `thenable` with every value any key read of
/// those objects reaches.
#[test]
fn red_reactssr7_param_read_before_its_first_write_is_the_argument() {
    let v = go_calls(&format!(
        "{CLASSES}function h(b: any) {{ b.go(); if (json.c) {{ b = new N(); }} }}\nh(new M());\n"
    ));
    assert!(mono(&v[0]), "the entry read sees only the argument: {v:?}");
}

/// Control: an initializer of the parameter list that assigns an earlier
/// parameter runs after that parameter was bound and before the body
/// (ECMA-262 10.2.11 steps 24-26): the body's first read sees its value.
#[test]
fn param_assigned_by_a_later_default_has_no_entry_version() {
    for f in [
        "function h(b: any, d: any = (b = new N())) {{ b.go(); return d; }}",
        "function h(b: any, d: any = (b = new N())) {{ b.go(); b = new M(); return d; }}",
        "function h(b: any, d: any = [0, (b = new N())]) {{ b.go(); b = new M(); return d; }}",
        "function h(b: any, d: any = (() => (b = new N()))()) {{ b.go(); b = new M(); return d; }}",
    ] {
        let v = go_calls(&format!(
            "{CLASSES}{}\nh(new M());\n",
            f.replace("{{", "{").replace("}}", "}")
        ));
        assert!(
            !mono(&v[0]),
            "the default's write reaches the read: {f}: {v:?}"
        );
    }
}

/// The `trackUsedThenable` shape: reads before the write in one arm of a
/// `?:` (the other arm, the test) see the argument; the read after the write
/// in the arm sees the written value.
#[test]
fn red_reactssr7_param_written_in_a_conditional_arm() {
    let v = go_calls(&format!(
        "{CLASSES}function h(s: any, t: any) {{ s.go(); json.c ? s.go() : ((s = t), s.go()); }}\nh(new M(), new N());\n"
    ));
    assert!(mono(&v[0]) && mono(&v[1]), "reads before the write: {v:?}");
    assert!(mono(&v[2]), "the read after the write in the arm: {v:?}");
}

/// Control: a read after the write keeps the argument and the write.
#[test]
fn reactssr7_control_read_after_the_write_keeps_both() {
    let v = go_calls(&format!(
        "{CLASSES}function h(b: any) {{ if (json.c) {{ b = new N(); }} b.go(); }}\nh(new M());\n"
    ));
    assert!(!mono(&v[0]), "both reach the read after the if: {v:?}");
}

/// Control: a read in a loop before the loop's write of the parameter sees
/// the back edge's value too.
#[test]
fn reactssr7_control_loop_back_edge_reaches_the_entry_read() {
    let v = go_calls(&format!(
        "{CLASSES}function h(b: any) {{ for (let i = 0; i < json.n; i++) {{ b.go(); b = new N(); }} }}\nh(new M());\n"
    ));
    assert!(!mono(&v[0]), "the second iteration reads N: {v:?}");
}

/// Control: a closure that writes the parameter may run before the read.
#[test]
fn reactssr7_control_closure_written_param_keeps_all() {
    let v = go_calls(&format!(
        "{CLASSES}function h(b: any) {{ const f = () => {{ b = new N(); }}; f(); b.go(); }}\nh(new M());\n"
    ));
    assert!(!mono(&v[0]), "f writes N before the read: {v:?}");
}

/// Control: what `.call` passes reaches the entry read (the argument node is
/// the parameter's interface).
#[test]
fn reactssr7_control_call_argument_reaches_the_entry_read() {
    let v = go_calls(&format!(
        "{CLASSES}function h(b: any) {{ b.go(); b = new M(); }}\nh(new M());\nh.call(null, new N());\n"
    ));
    assert!(
        !mono(&v[0]),
        "the N passed by .call reaches the read: {v:?}"
    );
}

/// Rule PARAM-ENTRY for a rest parameter: it is bound to a fresh Array of
/// the remaining arguments before the body's first statement runs (ECMA-262
/// 10.2.11 FunctionDeclarationInstantiation, 8.6.3 BindingRestElement), so
/// until the body's first write a read of it sees that array alone. Three's
/// node functions reuse theirs: `params = params.length > 1 ? params :
/// nodeObjects(params[0])`.
#[test]
fn red_rest_param_read_before_its_first_write_is_the_made_array() {
    let v = go_calls(&format!(
        "{CLASSES}function h(...r: any[]) {{ r[0].go(); if (json.c) {{ r = [new N()]; }} }}\nh(new M());\n"
    ));
    assert!(mono(&v[0]), "the entry read sees only the arguments: {v:?}");
}

/// The shape of three's `call`: the value the write takes from the callee is
/// an argument itself, whose own index keys are no arguments.
#[test]
fn red_rest_param_replaced_by_what_a_callee_returns() {
    let v = go_calls(&format!(
        "{CLASSES}function w(o: any) {{ o[0] = new N(); return o; }}\nfunction c(f: any, ...p: any[]) {{ p[0].go(); p = p.length > 1 ? p : w(p[0]); return p; }}\nc(1, new M());\nc(1, new M(), new M());\n"
    ));
    assert!(mono(&v[0]), "no stored index key is an argument: {v:?}");
}

/// A class constructor's captured values follow its rest parameter in the
/// HIR; the rest parameter still has its entry version.
#[test]
fn red_rest_param_of_a_constructor_that_captures() {
    let v = go_calls(&format!(
        "{CLASSES}function mk(x: any) {{ return class {{ y: any; constructor(...r: any[]) {{ r[0].go(); this.y = x; r = [new N()]; this.y = r; }} }}; }}\nconst K = mk(json.k);\nnew K(new M());\n"
    ));
    assert!(mono(&v[0]), "the entry read sees only the arguments: {v:?}");
}

/// Controls: where something else may reach the read of a rest parameter,
/// the read keeps it: a write by a closure, a read inside a closure, a write
/// in an earlier parameter's initializer, a loop's back edge, a join after a
/// conditional write, a resumed generator or async body.
#[test]
fn rest_param_control_other_writes_reach_the_read() {
    for f in [
        "function h(...r: any[]) { const f = () => { r = [new N()]; }; f(); r[0].go(); }",
        "function h(...r: any[]) { const f = () => r[0].go(); r = [new N()]; f(); }",
        "function h(a: any = (r = [new N()]), ...r: any[]) { r[0].go(); r = [new M()]; }",
        "function h(...r: any[]) { for (let i = 0; i < json.n; i++) { r[0].go(); r = [new N()]; } }",
        "function h(...r: any[]) { if (json.c) { r = [new N()]; } r[0].go(); }",
        "function* h(...r: any[]) { for (;;) { r[0].go(); yield 0; r = [new N()]; } }",
        "async function h(...r: any[]) { for (;;) { r[0].go(); await 0; r = [new N()]; } }",
    ] {
        let v = go_calls(&format!(
            "{CLASSES}{f}\nconst g: any = h(new M(), new M());\nif (json.d) {{ g.next(); g.next(); }}\n"
        ));
        assert!(!mono(&v[0]), "the N reaches the read: {f}: {v:?}");
    }
}

/// Control: the entry version is the array, not a copy of its contents: a
/// store into it before the read is seen.
#[test]
fn rest_param_control_a_store_into_the_array_is_seen() {
    for s in [
        "if (json.c) r[0] = new N();",
        "if (json.c) r[json.i] = new N();",
        "if (json.c) { r.length = 0; r.push(new N()); }",
        "if (json.c) r.unshift(new N());",
        "const q = r; if (json.c) q[0] = new N();",
    ] {
        let v = go_calls(&format!(
            "{CLASSES}function h(...r: any[]) {{ {s} r[0].go(); r = []; }}\nh(new M());\n"
        ));
        assert!(!mono(&v[0]), "the stored N reaches the read: {s}: {v:?}");
    }
}

/// Control: after the write the read sees the written value alone, not the
/// argument, which has no `go`.
#[test]
fn rest_param_control_write_before_the_read() {
    let v = go_calls(&format!(
        "{CLASSES}class K {{ k = 1; }}\nfunction h(...r: any[]) {{ r = [new N()]; r[0].go(); }}\nh(new K());\n"
    ));
    assert!(mono(&v[0]), "the read sees the written N: {v:?}");
}

/// ACCREGION3 (rule STMT-COMMA): a statement whose whole expression is a
/// comma expression runs every element before the next statement of its
/// list (ECMA-262 13.16.1, 14.2.2), so a direct write `x = v` among the
/// leading elements is what the following statements read until the next
/// write of `x`, as after a statement `x = v;`. react-dom-server's minified
/// `renderElement` does `for (fallback in ((newProps = {}), props)) "ref"
/// !== fallback && (newProps[fallback] = props[fallback]);` (the for-in
/// head is lowered to `let obj = ((newProps = {}), props)`): the stores
/// went under an unknown key into the join of every write of `newProps`
/// (props, context values, caught errors), `runtime:Error` among them.
#[test]
fn red_accregion3_comma_statement_write_is_what_the_next_statements_read() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any = new N(); if (json.a) {{ b.go(); }} ((b = new M()), json.c); b.go(); }}\nh();\n"
    ));
    assert!(
        mono(&v[1]),
        "the read after the comma statement reads the M: {v:?}"
    );
}

/// The comma expression as a declaration's initializer.
#[test]
fn red_accregion3_comma_initializer_write_is_what_the_next_statements_read() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any = new N(); if (json.a) {{ b.go(); }} const t = ((b = new M()), json.c); b.go(); }}\nh();\n"
    ));
    assert!(
        mono(&v[1]),
        "the read after the declaration reads the M: {v:?}"
    );
}

/// The comma expression as a `for-in` head (the react-dom-server shape).
#[test]
fn red_accregion3_comma_for_in_head_write_is_what_the_body_reads() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any = new N(); if (json.a) {{ b.go(); }} for (const k in ((b = new M()), json.o)) {{ b.go(); }} }}\nh();\n"
    ));
    assert!(mono(&v[1]), "the loop body reads the M: {v:?}");
}

/// Control: a write that is not a leading element (inside a `&&`, it may
/// not run) gives the next statements no version.
#[test]
fn accregion3_control_conditional_write_in_a_comma_statement_is_no_version() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any = new N(); ((json.z && (b = new M())), json.c); b.go(); }}\nh();\n"
    ));
    assert!(!mono(&v[0]), "the write may not run: {v:?}");
}

/// Control: a later write in the list reaches the read.
#[test]
fn accregion3_control_later_write_after_the_comma_statement_reaches_the_read() {
    let v = go_calls(&format!(
        "{CLASSES}function h() {{ let b: any; ((b = new M()), json.c); if (json.e) b = new N(); b.go(); }}\nh();\n"
    ));
    assert!(!mono(&v[0]), "the N written later reaches b.go(): {v:?}");
}
