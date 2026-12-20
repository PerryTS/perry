//! Per-program singletons and per-node memos of the solve (SOLVEHANG4,
//! DESIGN WIDEN24 section 2 key 9), and what a runtime touch calls. Each
//! fixture changes when its rule is taken out.

use super::*;

/// A: one runtime `Error` for the program. A captured stack on an unknown
/// target throws the runtime error and the caught one is the next target:
/// with an error per request each round made a new one and the solve did
/// not end (also not in the finite fallback). With one it is a few
/// thousand units of work.
#[test]
fn one_runtime_error_per_program() {
    let pf = facts(
        r#"
declare const ext: any;
let t: any = ext;
for (let i = 0; i < 3; i++) {
  try { Error.captureStackTrace(t); } catch (e) { t = e; }
}
try { JSON.parse(process.argv.length > 9 ? "{}" : "{"); } catch (e) { t = e; }
console.log(t);
"#,
    );
    assert!(!pf.stats.aborted, "the solve finishes: {:?}", pf.stats);
    assert!(
        !pf.stats.widened,
        "the precise solve finishes: {:?}",
        pf.stats
    );
}

/// B: a runtime touch (`Protocol::Any`: a builtin method's argument, a
/// primitive method the model does not describe one by one, a typed-array
/// source, a `JSON.stringify` replacer list, a `Reflect.get` receiver)
/// calls only methods whose names the runtime spells. `zork` is no such
/// name and the program never calls it: its body stays inert (no published
/// site) or dead. `k` reaches no other code (nothing inspects it).
#[test]
fn a_runtime_touch_calls_no_program_method() {
    for touch in [
        "new Date().setUTCMilliseconds(k)",
        "(5).toLocaleString(\"en\", k)",
        "\"abc\".localeCompare(k)",
        "new Uint8Array(k).length",
        "JSON.stringify(1, k)",
        "Reflect.get({ x: 1 }, \"x\", k)",
    ] {
        let pf = facts(&format!(
            "class K {{ a = 1; zork() {{ console.log((this as any).zzq); }} }}\n\
             const k: any = new K();\nconst r: any = {touch};\nconsole.log(typeof r, k.a);\n"
        ));
        assert!(!pf.stats.aborted, "the solve finishes: {:?}", pf.stats);
        let live = pf
            .sites
            .iter()
            .any(|s| s.key == "zzq" && s.verdict != Verdict::Dead);
        eprintln!("SH4B {touch}: zork {}", if live { "runs" } else { "inert" });
        assert!(!live, "{touch}: zork ran:\n{}", pf.dump_text());
    }
}

fn nodes(src: &str) -> i64 {
    let pf = facts(src);
    assert!(!pf.stats.aborted, "the solve finishes: {:?}", pf.stats);
    pf.stats.nodes as i64
}

/// `n` receiver classes, `body` run on each (`o`), after `pre`.
fn receivers(n: usize, pre: &str, body: &str) -> String {
    let mut s = format!("{pre}\nconst os: any[] = [];\n");
    for i in 0..n {
        s.push_str(&format!("class C{i} {{}}\nos.push(new C{i}());\n"));
    }
    s.push_str(&format!("for (const o of os) {{ {body} }}\n"));
    s
}

/// C: one `Error.prepareStackTrace` hook node for the program. One stack
/// getter (installed on `base`) runs once per receiver token (objects
/// inheriting from `base`). Rule R-ACC-RECV: each receiver's read is the
/// getter's own call on that receiver (ECMA-262 10.1.8.1 step 7), and the
/// getter's run calls the hook with that receiver and its own structured
/// stack, so the hook is called once per receiver: one solver call each,
/// keyed by the one hook node, and no more (a hook node per run of one call
/// made a new hook call per run, and the calls never settled). Before the
/// rule the group's one call ran the getter for every receiver, so the hook
/// was one call that joined the receivers.
#[test]
fn one_stack_hook_per_program() {
    let src = |n: usize| {
        let mut s = String::from(
            "(Error as any).prepareStackTrace = (e: any, f: any) => f.length;\n\
             const base: any = {};\nError.captureStackTrace(base);\nconst kids: any[] = [];\n",
        );
        for _ in 0..n {
            s.push_str("kids.push(Object.create(base));\n");
        }
        s.push_str("for (const k of kids) { console.log(k.stack); }\n");
        s
    };
    let calls = |n| {
        let pf = facts(&src(n));
        assert!(!pf.stats.aborted, "the solve finishes: {:?}", pf.stats);
        (pf.stats.solver_calls, pf.stats.nodes)
    };
    let (c1, c4, c8) = (calls(1), calls(4), calls(8));
    eprintln!("SH4C {c1:?} {c4:?} {c8:?}");
    assert_eq!(
        (c1.0, c4.0, c8.0),
        (1, 4, 8),
        "one hook call per receiver: {c1:?} for 1 receiver, {c4:?} for 4, {c8:?} for 8"
    );
    // What a receiver adds is the same for each one.
    assert_eq!(
        (c4.1 - c1.1) * 4,
        (c8.1 - c4.1) * 3,
        "nodes per receiver: {c1:?} {c4:?} {c8:?}"
    );
}

/// C: a hook whose result is captured and read again. One hook node: the
/// solve ends.
#[test]
fn a_stack_hook_loop_ends() {
    let pf = facts(
        r#"
(Error as any).prepareStackTrace = (e: any, f: any) => {
  const o: any = {}; Error.captureStackTrace(o); return o;
};
let x: any = {};
for (let i = 0; i < 3; i++) { Error.captureStackTrace(x); x = x.stack; }
console.log(x);
"#,
    );
    eprintln!(
        "SH4L {:?} {} {}",
        pf.stats.widened, pf.stats.nodes, pf.stats.work
    );
    assert!(!pf.stats.aborted, "the solve finishes: {:?}", pf.stats);
}

/// D: one prototype-objects filter node per given node: what the
/// prototype changes add over the same program without them does not grow
/// with the filter: one node for the given node, not one per receiver
/// token run.
#[test]
fn one_proto_filter_per_given_node() {
    let pre = "class P {}\nconst p: any = process.argv.length > 9 ? null : P.prototype;";
    let cost = |n| {
        nodes(&receivers(n, pre, "Object.setPrototypeOf(o, p);")) - nodes(&receivers(n, pre, ""))
    };
    let (c1, c4) = (cost(1), cost(4));
    eprintln!("SH4D {c1} {c4}");
    // Each further receiver token adds its own prototype-change watch (3
    // nodes) and no filter node: a filter node per run made it 4.
    assert!(
        c4 - c1 <= 3 * 3,
        "prototype changes: {c1} nodes for 1 receiver, {c4} for 4"
    );
}

/// E: the solve has no limit unless one is set (owner 2026-12-12); `Some(0)`
/// is none.
#[test]
fn limits_are_explicit_only() {
    assert_eq!(FactsConfig::default().solve_bounds(), (0, 0, 0));
    let none = FactsConfig {
        max_pts: Some(0),
        max_work: Some(0),
        ..FactsConfig::default()
    };
    assert_eq!(none.solve_bounds(), (0, 0, 0));
    let set = FactsConfig {
        max_pts: Some(800),
        max_work: Some(5),
        ..FactsConfig::default()
    };
    assert_eq!(set.solve_bounds(), (800, 5, 100));
}
