//! WEB1 P1: the def-use webs of a body's private locals (`gen/webs.rs`),
//! checked on HIR lowered from source. Each test renders the webs of the
//! named locals: `[defs | uses]` per web in order of first def, defs labelled
//! by what they store (`=1`, `='s'`, `=rows[]`, `++`, `param`, `decl`,
//! `catch`, `=…` for other values), uses numbered in evaluation order;
//! `dead(...)` lists defs no read sees; `excluded(Reason)` a local that is
//! not split.

use crate::r#gen::webs::{body_webs, for_child_stmts, own_exprs, BodyWebs, ModuleElig, Role, Site};
use perry_hir::{Expr, Function, Module, Stmt};
use std::collections::HashMap;

fn lower(src: &str, file: &str) -> Module {
    let ast = perry_parser::parse_typescript(src, file).expect("parses");
    let mut hir = perry_hir::lower_module(&ast, "t", file).expect("lowers");
    perry_transform::transform_async_to_generator(&mut hir);
    perry_transform::transform_generators(&mut hir);
    hir
}

fn func<'m>(m: &'m Module, name: &str) -> &'m Function {
    m.functions
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no function {name}"))
}

/// Names and def labels of a body's sites.
#[derive(Default)]
struct Labels {
    names: HashMap<u32, String>,
    defs: HashMap<Site, String>,
}

fn value_label(e: &Expr, names: &HashMap<u32, String>) -> String {
    match e {
        Expr::Number(n) => format!("={n}"),
        Expr::Integer(n) => format!("={n}"),
        Expr::String(s) => format!("='{s}'"),
        Expr::Bool(b) => format!("={b}"),
        Expr::Undefined => "=undefined".into(),
        Expr::LocalGet(l) => format!("={}", names.get(l).map_or("?", |s| s.as_str())),
        Expr::IndexGet { object, .. } => match object.as_ref() {
            Expr::LocalGet(l) => format!("={}[]", names.get(l).map_or("?", |s| s.as_str())),
            _ => "=…[]".into(),
        },
        Expr::PropertyGet {
            object, property, ..
        } => match object.as_ref() {
            Expr::LocalGet(l) => {
                format!("={}.{property}", names.get(l).map_or("?", |s| s.as_str()))
            }
            _ => format!("=….{property}"),
        },
        _ => "=…".into(),
    }
}

fn label_body(params: &[perry_hir::Param], body: &[Stmt]) -> Labels {
    let mut lb = Labels::default();
    for p in params {
        lb.names.insert(p.id, p.name.clone());
        lb.defs.insert(Site::param(p), "param".into());
    }
    fn names_of(s: &Stmt, lb: &mut Labels) {
        match s {
            Stmt::Let { id, name, .. } => {
                lb.names.insert(*id, name.clone());
            }
            Stmt::Try { catch: Some(c), .. } => {
                if let Some((id, name)) = &c.param {
                    lb.names.insert(*id, name.clone());
                    lb.defs.insert(Site::catch(c), "catch".into());
                }
            }
            _ => {}
        }
        for_child_stmts(s, &mut |c| names_of(c, lb));
    }
    for s in body {
        names_of(s, &mut lb);
    }
    fn expr_defs(e: &Expr, lb: &mut Labels) {
        match e {
            Expr::LocalSet(_, v) => {
                let l = value_label(v, &lb.names);
                lb.defs.insert(Site::expr(e), l);
            }
            Expr::Update { .. } => {
                lb.defs.insert(Site::expr(e), "++".into());
            }
            Expr::ScopedTemp { .. } => {
                lb.defs.insert(Site::expr(e), "temp".into());
            }
            Expr::Closure { .. } => return,
            _ => {}
        }
        perry_hir::walker::walk_expr_children(e, &mut |c| expr_defs(c, lb));
    }
    fn stmt_defs(s: &Stmt, lb: &mut Labels) {
        if let Stmt::Let { init, .. } = s {
            let l = match init {
                Some(v) => value_label(v, &lb.names),
                None => "decl".into(),
            };
            lb.defs.insert(Site::stmt(s), l);
        }
        own_exprs(s, &mut |e| expr_defs(e, lb));
        for_child_stmts(s, &mut |c| stmt_defs(c, lb));
    }
    for p in params {
        if let Some(d) = &p.default {
            expr_defs(d, &mut lb);
        }
    }
    for s in body {
        stmt_defs(s, &mut lb);
    }
    lb
}

fn render(m: &Module, params: &[perry_hir::Param], body: &[Stmt], locals: &[&str]) -> String {
    let elig = ModuleElig::compute(m);
    let bw = body_webs(&elig, params, body);
    let lb = label_body(params, body);
    render_webs(&elig, &bw, &lb, locals)
}

fn render_webs(elig: &ModuleElig, bw: &BodyWebs, lb: &Labels, locals: &[&str]) -> String {
    let mut out = Vec::new();
    for name in locals {
        let ids: Vec<u32> = {
            let mut v: Vec<u32> = lb
                .names
                .iter()
                .filter(|(_, n)| n == name)
                .map(|(&id, _)| id)
                .collect();
            v.sort();
            v
        };
        assert!(!ids.is_empty(), "no local {name}");
        for id in ids {
            if let Some(why) = elig.exclusion(id) {
                out.push(format!("{name}: excluded({why:?})"));
                continue;
            }
            let Some(lw) = bw.locals.iter().find(|l| l.local == id) else {
                out.push(format!("{name}: untracked"));
                continue;
            };
            // Uses numbered in evaluation order.
            let mut use_no = HashMap::new();
            for (site, l, _) in &bw.ssa.uses {
                if *l == id {
                    let n = use_no.len();
                    use_no.entry(*site).or_insert(n);
                }
            }
            let def = |s: &Site| lb.defs.get(s).cloned().unwrap_or_else(|| "?".into());
            let mut line = format!("{name}:");
            for w in &lw.webs {
                let mut d: Vec<String> = w.defs.iter().map(def).collect();
                if w.entry {
                    d.insert(0, "entry".into());
                }
                let mut u: Vec<usize> = w.uses.iter().map(|s| use_no[s]).collect();
                u.sort();
                let u: Vec<String> = u.iter().map(|n| format!("u{n}")).collect();
                line += &format!(" [{} | {}]", d.join(" "), u.join(" "));
            }
            if !lw.dead_defs.is_empty() {
                let d: Vec<String> = lw.dead_defs.iter().map(def).collect();
                line += &format!(" dead({})", d.join(" "));
            }
            out.push(line);
        }
    }
    out.join("\n")
}

fn webs(src: &str, f: &str, locals: &[&str]) -> String {
    let m = lower(src, "t.ts");
    let f = func(&m, f);
    render(&m, &f.params, &f.body, locals)
}

fn webs_js(src: &str, f: &str, locals: &[&str]) -> String {
    let m = lower(src, "t.js");
    let f = func(&m, f);
    render(&m, &f.params, &f.body, locals)
}

const G: &str = "function g(v: any) { console.log(v); }\n";

#[track_caller]
fn check(got: String, want: &str) {
    assert_eq!(got.trim(), want.trim(), "\n--- got ---\n{got}\n");
}

#[test]
fn straight_line_reuse_splits() {
    let src = format!("{G}function f() {{ let x: any = 1; g(x); x = 's'; g(x); }}");
    check(webs(&src, "f", &["x"]), "x: [=1 | u0] [='s' | u1]");
}

#[test]
fn if_else_joins_both_arms() {
    let src = format!(
        "{G}function f(a: any) {{ let x: any = 1; if (a) {{ x = 2; }} else {{ x = 3; }} g(x); x = 4; g(x); }}"
    );
    check(
        webs(&src, "f", &["x"]),
        "x: [=2 =3 | u0] [=4 | u1] dead(=1)",
    );
}

#[test]
fn if_without_else_keeps_the_prior_def() {
    let src = format!("{G}function f(a: any) {{ let x: any = 1; if (a) {{ x = 2; }} g(x); }}");
    check(webs(&src, "f", &["x"]), "x: [=1 =2 | u0]");
}

#[test]
fn loop_back_edge_merges() {
    let src = format!(
        "{G}function f(a: any) {{ let x: any = 0; while (a) {{ g(x); x = 's'; }} g(x); x = true; g(x); }}"
    );
    check(webs(&src, "f", &["x"]), "x: [=0 ='s' | u0 u1] [=true | u2]");
}

#[test]
fn do_while_body_runs_before_the_test() {
    let src = format!(
        "{G}function f(a: any) {{ let x: any = 0; g(x); x = 1; do {{ x = 2; }} while (g(x)); g(x); }}"
    );
    check(
        webs(&src, "f", &["x"]),
        "x: [=0 | u0] [=2 | u1 u2] dead(=1)",
    );
}

/// A loop behind a jump is dead as a whole: no path enters it, so its header
/// has no live pred and its back edge carries nothing. (A header left alive
/// was a cycle without an entry, in which a read never ended.)
#[test]
fn a_loop_behind_a_jump_is_dead() {
    let f = |jump: &str, inner: &str| {
        webs(
            &format!(
                "function f(n: number) {{ let r = 0; while (n < 9) {{ n = n + 1; r = n; {jump} {inner} }} return r; }}"
            ),
            "f",
            &["n", "r"],
        )
    };
    for jump in ["return n;", "break;", "throw n;", "continue;"] {
        let want = f(jump, "");
        for inner in [
            "for (let j = 3; j > 0; j--) {}",
            "for (let j = 0; ; j++) { if (j > 3) break; }",
            "for (let j = 0; j < 3; j++) { if (j > 1) continue; for (let k = 0; k < 3; k++) {} }",
            "for (;;) {}",
            "let j = 0; while (j < 3) { j++; }",
            "let j = 0; do { j++; } while (j < 3);",
            "for (let j = 0; j < 3; j++) { try { j++; } catch { j--; } finally { j++; } }",
            "try { for (let j = 0; j < 3; j++) {} } catch {}",
            "for (const x of [1, 2]) {}",
        ] {
            let got = f(jump, inner);
            assert_eq!(got, want, "{jump} {inner}");
        }
    }
}

/// FOR-ASSIGN: `var i` holds a row, then is reused as a counter assigned by
/// the loop's init.
#[test]
fn for_assign_counter_is_its_own_web() {
    let src = format!(
        "{G}function f(rows: any, n: any) {{ var i: any; i = rows[n]; g(i); for (i = 0; i < n; i++) g(rows[i]); }}"
    );
    check(
        webs(&src, "f", &["i"]),
        "i: [=rows[] | u0] [=0 ++ | u1 u2 u3] dead(=undefined decl)",
    );
}

#[test]
fn try_writes_reach_catch_and_finally() {
    let src = format!(
        "{G}function f(a: any) {{ let x: any = 0; g(x); x = 1;
           try {{ x = 2; g(a); x = 3; }} catch (e) {{ g(x); x = 4; }} finally {{ g(x); }}
           g(x); x = 5; g(x); }}"
    );
    check(
        webs(&src, "f", &["x"]),
        "x: [=0 | u0] [=1 =2 =3 =4 | u1 u2 u3] [=5 | u4]",
    );
}

#[test]
fn try_write_reaches_finally_after_return_break_continue() {
    let src = format!(
        "{G}function f(a: any) {{ let x: any = 0;
           for (let k = 0; k < 3; k++) {{
             try {{ x = 1; if (a === 1) continue; x = 2; if (a === 2) break; x = 3; if (a === 3) return; x = 4; }}
             finally {{ g(x); }}
           }}
           g(x); }}"
    );
    check(webs(&src, "f", &["x"]), "x: [=0 =1 =2 =3 =4 | u0 u1]");
}

#[test]
fn nested_finally_sees_inner_writes() {
    let src = format!(
        "{G}function f(a: any) {{ let x: any = 0;
           try {{ try {{ x = 1; g(a); x = 2; }} finally {{ x = 3; }} }} catch (e) {{ g(x); }}
           x = 9; g(x); }}"
    );
    // A throw in the inner finally before its write reaches the catch with
    // 1 or 2 (any expression may throw: the finally entry is a block of the
    // outer try), so the catch sees all four.
    check(webs(&src, "f", &["x"]), "x: [=0 =1 =2 =3 | u0] [=9 | u1]");
}

#[test]
fn catch_param_reassigned() {
    let src =
        format!("{G}function f() {{ try {{ g(1); }} catch (e: any) {{ g(e); e = 2; g(e); }} }}");
    check(webs(&src, "f", &["e"]), "e: [catch | u0] [=2 | u1]");
}

#[test]
fn labelled_break_and_continue_out_of_nested_loops() {
    let src = format!(
        "{G}function f(a: any, b: any) {{ let x: any = 0; g(x); x = 1;
           outer: for (let i = 0; i < 3; i++) {{
             for (let j = 0; j < 3; j++) {{
               if (a) {{ x = 2; continue outer; }}
               if (b) {{ x = 3; break outer; }}
               x = 4;
             }}
           }}
           g(x); x = 5; g(x); }}"
    );
    check(
        webs(&src, "f", &["x"]),
        "x: [=0 | u0] [=1 =2 =3 =4 | u1] [=5 | u2]",
    );
}

#[test]
fn labelled_block_break() {
    let src = format!(
        "{G}function f(a: any) {{ let x: any = 0; g(x); x = 1; blk: {{ if (a) {{ x = 2; break blk; }} x = 3; }} g(x); }}"
    );
    check(
        webs(&src, "f", &["x"]),
        "x: [=0 | u0] [=2 =3 | u1] dead(=1)",
    );
}

#[test]
fn switch_fallthrough_and_default_in_the_middle() {
    let src = format!(
        "{G}function f(a: any) {{ let x: any = 0; g(x); x = 1;
           switch (a) {{ case 1: x = 2; case 2: g(x); break; default: x = 3; case 3: g(x); }}
           x = 9; g(x); }}"
    );
    // case 2 is entered by its test (x = 1) or by falling through from
    // case 1 (x = 2); case 3 by its test (1) or from default (3).
    check(
        webs(&src, "f", &["x"]),
        "x: [=0 | u0] [=1 =2 =3 | u1 u2] [=9 | u3]",
    );
}

#[test]
fn switch_without_default_exits_on_no_match() {
    let src = format!(
        "{G}function f(a: any) {{ let x: any = 0; switch (a) {{ case 1: x = 2; break; case 2: x = 3; break; }} g(x); }}"
    );
    check(webs(&src, "f", &["x"]), "x: [=0 =2 =3 | u0]");
}

#[test]
fn short_circuit_and_conditional_defs() {
    let src = format!(
        "{G}function f(a: any) {{ let x: any = 0; g(x); x = 1; a && (x = 2); g(x);
           x = 5; g(a ? (x = 6) : 7); g(x); x = 8; a ?? (x = 9); g(x); }}"
    );
    check(
        webs(&src, "f", &["x"]),
        "x: [=0 | u0] [=1 =2 | u1] [=5 =6 | u2] [=8 =9 | u3]",
    );
}

#[test]
fn compound_assignment_and_increment() {
    let src = format!(
        "{G}function f() {{ let x: any = 0; x += 2; g(x); x++; g(x); x = 'a'; g(x); x ||= 3; g(x); }}"
    );
    // `x += 2` reads 0 only and `x++` reads the sum only: each read sees one
    // def, so they are separate webs; `x ||= 3` reads 'a' and the read after
    // it sees 'a' or 3.
    check(
        webs(&src, "f", &["x"]),
        "x: [=0 | u0] [=… | u1 u2] [++ | u3] [='a' =3 | u4 u5 u6]",
    );
}

#[test]
fn comma_sequence_orders_defs() {
    let src =
        format!("{G}function f() {{ let x: any = 0; g(x); g((x = 1, x)); g((x = 's', x)); }}");
    check(
        webs(&src, "f", &["x"]),
        "x: [=0 | u0] [=1 | u1] [='s' | u2]",
    );
}

#[test]
fn destructuring_writes() {
    let src = format!(
        "{G}function f(arr: any, obj: any) {{ let x: any = 1; g(x); [x] = arr; g(x); ({{ x }} = obj); g(x); }}"
    );
    check(
        webs(&src, "f", &["x"]),
        "x: [=1 | u0] [=__destruct_value_10 | u1] [=__destruct_value_14 | u2]",
    );
}

#[test]
fn param_reuse_splits() {
    let src =
        format!("{G}function f(t: any, p: any) {{ g(t); t = t.type; g(t); p = p.props; g(p); }}");
    check(
        webs(&src, "f", &["t", "p"]),
        "t: [param | u0 u1] [=t.type | u2]\np: [param | u0] [=p.props | u1]",
    );
}

#[test]
fn default_param_value() {
    let src = format!("{G}function f(a: any = 5) {{ g(a); a = 's'; g(a); }}");
    // Lowering tests the argument in the body (`if (a === undefined) a = 5`).
    check(webs(&src, "f", &["a"]), "a: [param =5 | u0 u1] [='s' | u2]");
}

#[test]
fn var_redeclared() {
    let src = format!(
        "{G}function f(a: any) {{ var x: any = 1; g(x); if (a) {{ var x: any = 2; }} g(x); }}"
    );
    // The read after the `if` sees 1 or 2; 1 is also the first read's.
    check(
        webs(&src, "f", &["x"]),
        "x: [=1 =2 | u0 u1] dead(=undefined)",
    );
}

/// A `var x;` redeclaration keeps the prior value (codegen let_stmt.rs
/// #1803): in a loop, the read after it sees the previous iteration's write.
#[test]
fn var_without_init_in_a_loop_keeps_the_prior_value() {
    let src = format!(
        "{G}function f(a: any) {{ for (let k = 0; k < 2; k++) {{ var x: any; g(x); x = 1; }} }}"
    );
    let got = webs(&src, "f", &["x"]);
    let first = got.split('[').nth(1).unwrap_or("");
    assert!(first.contains("=1") && first.contains("u0"), "{got}");
}

#[test]
fn let_in_a_loop_is_one_slot() {
    let src = format!("{G}function f(a: any) {{ while (a) {{ let y: any; g(y); y = 1; g(y); }} }}");
    // `let y;` lowers with an explicit `undefined` initializer: a fresh
    // binding per iteration.
    check(webs(&src, "f", &["y"]), "y: [=undefined | u0] [=1 | u1]");
}

#[test]
fn optional_chain_with_a_def_in_an_argument() {
    let src =
        format!("{G}function f(o: any) {{ let x: any = 0; g(x); x = 1; o?.m(x = 2); g(x); }}");
    check(webs(&src, "f", &["x"]), "x: [=0 | u0] [=1 =2 | u1]");
}

#[test]
fn for_of_binding_reuse() {
    let src = format!(
        "{G}function f(xs: any) {{ let v: any = 0; g(v); for (v of xs) {{ g(v); }} g(v); }}"
    );
    // The read after the loop sees 0 (no iteration) or the last element.
    check(
        webs(&src, "f", &["v"]),
        "v: [=0 =__forof_value_10 | u0 u1 u2]",
    );
}

// ── exclusions ─────────────────────────────────────────────────────────

#[test]
fn captured_local_is_excluded() {
    let src =
        format!("{G}function f() {{ let x: any = 1; const c = () => {{ x = 2; }}; c(); g(x); }}");
    check(webs(&src, "f", &["x"]), "x: excluded(Captured)");
}

#[test]
fn read_only_captured_local_is_excluded() {
    let src = format!("{G}function f() {{ let x: any = 1; const c = () => x; x = 2; g(c()); }}");
    check(webs(&src, "f", &["x"]), "x: excluded(Captured)");
}

#[test]
fn boxed_local_is_excluded() {
    let src = format!(
        "{G}function f() {{ function h() {{ return y; }} g(h()); let y: any = 1; y = 2; g(y); }}"
    );
    let got = webs(&src, "f", &["y"]);
    assert!(got.starts_with("y: excluded("), "{got}");
}

#[test]
fn mapped_arguments_parameter_is_excluded() {
    let src = "function f(a) { arguments[0] = 2; a = 3; return a; }\nf(1);";
    check(webs_js(src, "f", &["a"]), "a: excluded(MappedArgs)");
}

#[test]
fn with_name_is_excluded() {
    let src = "function f(o) { var x = 1; with (o) { x = x + 2; } return x; }\nf({});";
    check(webs_js(src, "f", &["x"]), "x: excluded(With)");
}

/// The write a `with` body leaves to the variable is one of its defs.
#[test]
fn with_write_joins_the_def_before_it() {
    let src = "function f(o) { var x = 1; with (o) { x = 2; } return x; }\nf({});";
    check(
        webs_js(src, "f", &["x"]),
        "x: [=1 =? | u0] dead(=undefined)",
    );
}

#[test]
fn module_scope_binding_is_excluded() {
    let src = format!("{G}let x: any = 1; g(x); x = 2; g(x);");
    let m = lower(&src, "t.ts");
    check(render(&m, &[], &m.init, &["x"]), "x: excluded(ModuleScope)");
}

// ── react-dom-server shapes ────────────────────────────────────────────

/// The web of the read of `local` that is argument `arg` of the first call
/// matching `callee` (a `<obj>.<prop>` method call or a named function).
fn web_defs_at_call(
    m: &Module,
    f: &Function,
    local: &str,
    pick: &dyn Fn(&Expr) -> bool,
) -> Vec<String> {
    let elig = ModuleElig::compute(m);
    let bw = body_webs(&elig, &f.params, &f.body);
    let lb = label_body(&f.params, &f.body);
    let id = *lb.names.iter().find(|(_, n)| *n == local).expect("local").0;
    let mut found = None;
    fn find<'e>(e: &'e Expr, pick: &dyn Fn(&Expr) -> bool, id: u32, out: &mut Option<Site>) {
        if out.is_some() {
            return;
        }
        if pick(e) {
            perry_hir::walker::walk_expr_children(e, &mut |c| {
                if matches!(c, Expr::LocalGet(l) if *l == id) && out.is_none() {
                    *out = Some(Site::expr(c));
                }
            });
        }
        if let Expr::Closure { .. } = e {
            return;
        }
        perry_hir::walker::walk_expr_children(e, &mut |c| find(c, pick, id, out));
    }
    fn walk(s: &Stmt, pick: &dyn Fn(&Expr) -> bool, id: u32, out: &mut Option<Site>) {
        own_exprs(s, &mut |e| find(e, pick, id, out));
        for_child_stmts(s, &mut |c| walk(c, pick, id, out));
    }
    for s in &f.body {
        walk(s, pick, id, &mut found);
    }
    let site = found.expect("call site");
    let (_, web) = bw.site_web[&(site, Role::Use)];
    let lw = bw.locals.iter().find(|l| l.local == id).unwrap();
    lw.webs[web.unwrap() as usize]
        .defs
        .iter()
        .map(|s| lb.defs.get(s).cloned().unwrap_or_default())
        .collect()
}

fn method_call(prop: &'static str) -> impl Fn(&Expr) -> bool {
    move |e| match e {
        Expr::Call { callee, .. } => {
            matches!(callee.as_ref(), Expr::PropertyGet { property, .. } if property == prop)
        }
        _ => false,
    }
}

/// renderSuspenseListRows: `i` holds a row (`i = rows[n]`) in one loop and
/// is a counter in another; a `rows[i]` key never sees a row.
#[test]
fn rds_suspense_list_rows_counter_apart_from_rows() {
    let src = include_str!("webs_fixtures/rds_suspense_list_rows.js");
    let m = lower(src, "t.js");
    let f = func(&m, "renderSuspenseListRows");
    let got = render(&m, &f.params, &f.body, &["i", "n", "resumeSlots"]);
    let i_line = got.lines().find(|l| l.starts_with("i:")).unwrap();
    // Every web of `i` that holds the row def holds nothing else.
    for web in i_line.split('[').skip(1) {
        let defs = web.split('|').next().unwrap();
        if defs.contains("=rows[]") {
            assert_eq!(defs.trim(), "=rows[]", "{got}");
        }
    }
    // `for (var n = 0; ...)` binds the function's one `n` (its entry
    // `undefined` is a dead def of that binding, not a second local).
    check(
        got,
        "i: [=… | u0 u1 u2 u3 u4 u5] [=rows[] | u6] [=… ++ | u7 u8 u9 u10 u11 u12] dead(=undefined)\n\
         n: [=0 ++ | u0 u1 u2 u3] [=… | u4 u5 u6] [=….length | u7] dead(=undefined)\n\
         resumeSlots: [=….slots | u0 u1 u2 u3] [=0 ++ | u4 u5 u6 u7] [=rows[] | u8] [=….length | u9] dead(=undefined)",
    );
}

/// renderElement reassigns its parameter `type` ~20 times; the receiver of
/// `newProps.call(type)` (RDS 4490) sees only `type = props.children` (4478).
#[test]
fn rds_render_element_type_at_iterator_call() {
    let src = include_str!("webs_fixtures/rds_render_element.js");
    let m = lower(src, "t.js");
    let f = func(&m, "renderElement");
    let defs = web_defs_at_call(&m, f, "type", &method_call("call"));
    assert_eq!(defs, vec!["=props.children".to_string()]);
}

/// getIteratorFn reassigns its parameter: a simple parameter list without
/// `arguments`, so it is not mapped (10.4.4.7) and splits.
#[test]
fn rds_get_iterator_fn_param_splits() {
    let src = include_str!("webs_fixtures/rds_get_iterator_fn.js");
    check(
        webs_js(src, "getIteratorFn", &["maybeIterable"]),
        "maybeIterable: [param | u0 u1 u2 u3] [=… | u4 u5]",
    );
}
