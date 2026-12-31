//! Rule R-GEN-STEP-CTX (`Model::gen_step_lay`): what the body of a generator
//! creates belongs to the call that made the generator (ECMA-262 27.5.3,
//! 27.6.3), as what a closure creates belongs to the run that made it.

use super::*;

const HEAD: &str = "declare function ext(x?: any): any;
     class Aa { q = 1; } class Bb { q = 'b'; } class Cc { q = null; }
     const as: any[] = [new Aa()], bs: any[] = [new Bb()];
";

fn solved(body: &str, sabotage: Option<&str>) -> ProgramFacts {
    let pf = run(body, sabotage);
    assert!(!pf.stats.aborted && !pf.stats.widened, "{:?}", pf.stats);
    pf
}

/// The same, whether or not the solve ended below its limit.
fn run(body: &str, sabotage: Option<&str>) -> ProgramFacts {
    let src = format!("{HEAD}\n{body}");
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let mut hir = foreign_code(perry_hir::lower_module(&module, "t", "t.ts").expect("lowers"));
    perry_transform::transform_async_to_generator(&mut hir);
    perry_transform::transform_generators(&mut hir);
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        sabotage: sabotage.map(str::to_string),
        ..Default::default()
    };
    compute(&[("t.ts".to_string(), &hir)], &cfg)
}

/// The classes among Aa, Bb, Cc the read `.q` of `body` may find.
fn seen(body: &str, sabotage: Option<&str>) -> String {
    let pf = solved(body, sabotage);
    let s = site(&pf, "q");
    if s.top {
        return "unknown".into();
    }
    let on = |c: &&str| s.receivers.iter().any(|n| n.contains(*c));
    ["Aa", "Bb", "Cc"].into_iter().filter(on).collect()
}

/// The generator functions under test: each hands on the elements of its
/// argument, or of the array its receiver holds. `g1` gives an Aa, `g2` a Bb.
const MAKERS: &[(&str, &str)] = &[
    (
        "function",
        "function* each(xs: any): any { for (const x of xs) yield x; }
         const g1 = () => each(as), g2 = () => each(bs);",
    ),
    (
        "method",
        "class P { xs: any; constructor(xs: any) { this.xs = xs; }
           *each(): any { for (const x of this.xs) yield x; } }
         const p1 = new P(as), p2 = new P(bs);
         const g1 = () => p1.each(), g2 = () => p2.each();",
    ),
    (
        "generator over a generator",
        "class P { xs: any; constructor(xs: any) { this.xs = xs; }
           *in(): any { for (const x of this.xs) yield { c: x }; }
           *each(): any { for (const { c } of this.in()) yield c; } }
         const p1 = new P(as), p2 = new P(bs);
         const g1 = () => p1.each(), g2 = () => p2.each();",
    ),
    (
        "@@iterator",
        "class P { xs: any; constructor(xs: any) { this.xs = xs; }
           *[Symbol.iterator](): any { for (const x of this.xs) yield x; } }
         const p1 = new P(as), p2 = new P(bs);
         const g1 = (): any => p1, g2 = (): any => p2;",
    ),
];

/// Ways a method takes the elements of the generator its receiver holds.
const USERS: &[&str] = &[
    "for (const v of this.g) this.got = v;",
    "this.got = [...this.g][0];",
    "const [a] = this.g; this.got = a;",
    "this.got = Array.from(this.g)[0];",
    "const it = this.g[Symbol.iterator](); this.got = it.next().value;",
];

fn two(mk: &str, us: &str) -> String {
    format!(
        "{mk}\nclass H {{ got: any = null; g: any; constructor(g: any) {{ this.g = g; }} run() {{ {us} }} }}
         const h1 = new H(g1()), h2 = new H(g2()); h2.run(); h1.run(); h1.got.q;"
    )
}

#[test]
fn two_calls_of_one_generator_keep_their_elements_apart() {
    let mut bad = Vec::new();
    for (m, mk) in MAKERS {
        for us in USERS {
            let s = seen(&two(mk, us), None);
            if s != "Aa" {
                bad.push(format!("{m}, {us}: {s}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Negative control: without the rule the calls meet in one iterator.
#[test]
fn without_the_rule_the_calls_share_what_the_body_makes() {
    for (m, mk) in MAKERS {
        assert_eq!(seen(&two(mk, USERS[0]), Some("genstep")), "AaBb", "{m}");
    }
}

/// `yield*` hands on the results of the inner generator.
#[test]
fn a_delegate_hands_on_its_elements() {
    let mk = "class P { xs: any; constructor(xs: any) { this.xs = xs; }
           *in(): any { for (const x of this.xs) yield x; } *each(): any { yield* this.in(); } }
         const p1 = new P(as), p2 = new P(bs);
         const g1 = () => p1.each(), g2 = () => p2.each();";
    for us in USERS {
        holds(&two(mk, us), &["Aa"]);
    }
}

/// The results of a step are objects of the one call too.
#[test]
fn iterator_result_objects() {
    let mk = MAKERS[1].1;
    let s = seen(
        &format!("{mk}\nconst r2 = g2().next(), r1 = g1().next(); r1.value.q;"),
        None,
    );
    assert_eq!(s, "Aa");
}

/// Two objects one body makes are two receivers: their methods run apart.
const TWO_OBJECTS: &str =
    "class Box { u: any; get v() { return this.u; } set v(x: any) { this.u = x; } }
     class P { n = 1; *each(): any { const a = new Box(), b = new Box();
         a.v = new Aa(); b.v = new Bb(); if (this.n) yield a.v; } }
     [new P()].forEach((p: any) => { for (const v of p.each()) v.q; });";

#[test]
fn objects_the_body_makes_run_their_methods_apart() {
    assert_eq!(seen(TWO_OBJECTS, None), "Aa");
}

/// What must meet still meets: `body` finds at least `on`.
#[track_caller]
fn holds(body: &str, on: &[&str]) {
    let s = seen(body, None);
    for c in on {
        assert!(s == "unknown" || s.contains(c), "{c} in {body}: {s}");
    }
}

#[test]
fn one_generator_object_advanced_by_two_callers() {
    holds(
        "class P { n = 1; *each(): any { let c: any = new Aa(); while (this.n) { const x: any = yield c; if (x) c = x; } } }
         class H { g: any; constructor(g: any) { this.g = g; }
           put(x: any) { this.g.next(x); } take() { return this.g.next().value; } }
         const g = new P().each(), h = new H(g), k = new H(g);
         h.take(); h.put(new Bb()); k.take().q;",
        &["Aa", "Bb"],
    );
    // An array of the body, written through one result and read by another.
    holds(
        "class P { n = 1; *each(): any { const own: any[] = [new Aa()]; while (this.n) yield own; } }
         const o: any = { g: new P().each() };
         function f() { o.g.next().value[0] = new Bb(); } function h() { return o.g.next().value; }
         f(); h()[0].q;",
        &["Aa", "Bb"],
    );
}

#[test]
fn return_and_throw_into_a_suspended_generator() {
    holds(
        "class P { n = 1; *each(): any { const own: any[] = [new Aa()];
           try { yield own; } catch (e) { own[0] = e; yield own; } } }
         const g = new P().each(); g.next(); g.throw(new Bb()).value[0].q;",
        &["Aa", "Bb"],
    );
    holds(
        "class P { n = 1; *each(): any { const own: any[] = [new Aa()];
           try { yield own; } finally { own[0] = new Cc(); if (this.n) yield own; } } }
         const g = new P().each(); g.next(); g.return(new Bb()).value[0].q;",
        &["Aa", "Cc"],
    );
}

#[test]
fn a_generator_passed_to_unknown_code() {
    let s = seen(
        "class P { n = 1; *each(): any { let c: any = new Aa(); while (this.n) { const x: any = yield c; if (x) c = x; } } }
         const g = new P().each(); ext(g); g.next().value.q;",
        None,
    );
    assert_eq!(s, "unknown");
}

#[test]
fn async_generators() {
    let mk = "class P { xs: any; constructor(xs: any) { this.xs = xs; }
           async *each(): any { const own: any[] = []; for (const x of this.xs) own.push(x);
             for (const y of own) yield y; } }
         const p1 = new P(as), p2 = new P(bs);";
    let us = "async function run() { for await (const v of p2.each()) ext; for await (const v of p1.each()) v.q; } run();";
    holds(&format!("{mk}\n{us}"), &["Aa"]);
}

/// `n` levels of generators that make, or delegate to, generators.
fn levels(n: usize, shape: usize) -> String {
    let next = |i: usize| (i + 1) % n;
    let each = |f: &dyn Fn(usize) -> String| (0..n).map(f).collect::<String>();
    match shape {
        // One class whose generator delegates to itself over a chain.
        0 => {
            "class N { ks: any[] = []; *walk(): any { yield this; for (const k of this.ks) yield* k.walk(); } }\n"
                .to_string()
                + &each(&|i| match i {
                    0 => "const n0 = new N();\n".to_string(),
                    _ => format!("const n{i} = new N(); n{i}.ks.push(n{});\n", i - 1),
                })
                + &format!("for (const v of n{}.walk()) v.q;\n", n - 1)
        }
        // A ring of classes; each body makes the next level's objects.
        1 => {
            each(&|i| {
                let j = next(i);
                format!(
                    "class N{i} {{ d: number; constructor(d: number) {{ this.d = d; }}
                       *walk(): any {{ const a = new N{j}(this.d - 1), b = new N{j}(this.d - 2);
                         if (this.d > 0) {{ yield* a.walk(); yield* b.walk(); }} yield [this, a, b]; }} }}\n"
                )
            }) + "for (const v of new N0(3).walk()) v.q;\n"
        }
        // Mutual generator functions, two delegations in each body.
        2 => {
            each(&|i| {
                let (j, k) = (next(i), (i + n / 2) % n);
                format!(
                    "function* g{i}(d: number, xs: any): any {{ const own = [d, xs];
                       if (d > 0) {{ yield* g{j}(d - 1, own); for (const y of g{k}(d - 2, [own])) yield y; }} yield own; }}\n"
                )
            }) + "for (const v of g0(3, as)) v.q;\n"
        }
        // The same ring through a plain function that makes the generator.
        3 => {
            each(&|i| {
                let j = next(i);
                format!(
                    "function sub{i}(d: number, o: any): any {{ const w = [d, o]; return g{i}(d, w); }}
                     function* g{i}(d: number, xs: any): any {{ const own = [d, xs];
                       if (d > 0) {{ yield* sub{j}(d - 1, own); yield* sub{j}(d - 2, xs); }} yield own; }}\n"
                )
            }) + "for (const v of sub0(3, as)) v.q;\n"
        }
        // Shapes 0 and 2 with a loop in the place of `yield*`.
        5 => levels(n, 0).replace(
            "yield* k.walk();",
            "for (const y of k.walk()) yield y;",
        ),
        6 => {
            let s = levels(n, 2);
            let mut out = String::new();
            for part in s.split("yield* ") {
                if !out.is_empty() {
                    let (call, rest) = part.split_once(';').expect("a statement");
                    out += &format!("for (const w of {call}) yield w;{rest}");
                } else {
                    out += part;
                }
            }
            out
        }
        // A generator function made inside its own body.
        _ => {
            "function mk(d: number): any { return function* w(xs: any): any { const own = [...xs]; yield own;
               if (d > 0) yield* mk(d - 1)(own); if (d > 1) yield* w(own); }; }\n"
                .to_string()
                + &each(&|i| format!("for (const v of mk({i})(as)) v.q;\n"))
        }
    }
}

#[test]
fn recursion_ends_and_grows_no_faster() {
    let mut out = String::new();
    let mut bad = false;
    for shape in 0..7 {
        for n in [1usize, 2, 4, 8, 16] {
            let src = levels(n, shape);
            let on = solved(&src, None).stats.work;
            let off = solved(&src, Some("genstep")).stats.work;
            out += &format!("shape {shape}, {n} levels: {on} with the rule, {off} without\n");
            bad |= on * 10 > off * 13;
        }
    }
    assert!(!bad, "{out}");
}

/// A chain four times as long costs the rule no larger share: the iterator
/// objects a context adds are answered once per source (`gen_sources`), not
/// each over every copy of it.
#[test]
fn a_longer_chain_takes_the_same_share() {
    for shape in [0, 5] {
        for n in [8usize, 32] {
            let src = levels(n, shape);
            let on = solved(&src, None).stats.work;
            let off = solved(&src, Some("genstep")).stats.work;
            assert!(
                on * 100 <= off * 115,
                "shape {shape}, {n} levels: {on} against {off}"
            );
        }
    }
}

/// Negative control: a context per nested generator costs a multiple. In
/// some orders that solve reaches the limit, which is a multiple as well.
#[test]
fn a_context_per_nested_generator_grows() {
    let src = levels(8, 2);
    let deep = run(&src, Some("genstepdeep")).stats.work;
    let off = solved(&src, Some("genstep")).stats.work;
    assert!(deep > off * 4, "{deep} against {off}");
}
