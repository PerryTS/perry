//! Rule RECURSIVE-BIRTH: a class whose constructor makes objects of the
//! class at `k` sites is born per (site, outermost whole), not per ordering
//! of the sites (about e * k! contexts: decimal.js did not finish its solve).

/// The birth runs (kind 5) of the program `src`.
fn birth_runs(src: &str) -> usize {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &hir)], false, false);
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    g.m.sum.inst_key.keys().filter(|k| k.0 == 5).count()
}

fn sites(k: usize, new: &str) -> String {
    (0..k)
        .map(|i| new.replace('#', &i.to_string()))
        .collect::<String>()
}

#[test]
fn a_constructor_that_makes_its_own_class_births_per_site() {
    for k in [3, 6, 10] {
        let parts = sites(k, " this.k# = new D(#, n - 1);");
        let class = format!(
            "class D {{ [k: string]: any; constructor(v: number, n: number) {{ \
             this.v = v; if (n > 0) {{{parts} }} }} }}\n"
        );
        assert_eq!(birth_runs(&format!("{class}new D(1, 2);")), k + 1, "{k}");
        assert_eq!(
            birth_runs(&format!("{class}new D(1, 2); new D(2, 2);")),
            2 * (k + 1),
            "{k}, two wholes"
        );
    }
}

/// The parts made partly by a method the constructor calls, partly by the
/// constructor: the same chain.
#[test]
fn a_recursion_through_a_method_births_per_site() {
    let own = sites(4, " this.k# = new D(#, n - 1);");
    let more = sites(4, " this.m# = new D(#, n - 1);");
    let runs = birth_runs(&format!(
        "class D {{ [k: string]: any; constructor(v: number, n: number) {{ this.v = v; \
         if (n > 0) {{{own} this.fill(n); }} }}\n fill(n: number) {{{more} }} }}\n\
         new D(1, 2);"
    ));
    assert!(runs <= 32, "{runs}");
}

/// Methods that make their class through a function value no static call
/// names (decimal.js `divide`), and call the next method on the result.
#[test]
fn a_recursion_through_plain_functions_births_per_site() {
    let runs = |k: usize| {
        let methods = sites(
            k,
            " m#(n: number): any { return n <= 0 ? this : h#(this, n); }",
        );
        let helpers: String = (0..k)
            .map(|i| {
                let calls: String = (0..k)
                    .filter(|j| *j != i)
                    .map(|j| format!(" r = r.m{j}(n - 1);"))
                    .collect();
                format!(
                    "var h{i} = (function () {{ return function (x: any, n: number) {{ \
                     let r: any = new D(x.v + {i});{calls} return r; }}; }})();\n"
                )
            })
            .collect();
        birth_runs(&format!(
            "class D {{ v: any; constructor(v: any) {{ this.v = v; }}{methods} }}\n{helpers}\
             console.log(new D(1).m0(1).v);"
        ))
    };
    for k in [4, 8] {
        let n = runs(k);
        assert!(n <= k * k + k, "{k} methods: {n}");
    }
}

/// A part of another class stays per whole.
#[test]
fn parts_of_two_wholes_stay_apart() {
    let src = "class P { v: any; constructor(v: any) { this.v = v; } }\n\
        class W { p: P; constructor(v: any) { this.p = new P(v); } }\n\
        const a = new W(1), b = new W('x'); console.log(a.p.v, b.p.v);";
    assert_eq!(birth_runs(src), 4);
}
