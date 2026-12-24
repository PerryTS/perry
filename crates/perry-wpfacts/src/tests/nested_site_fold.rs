//! Rule NESTED-SITE-RUN folds a recursion by function, not by token. A
//! function declared inside a closure maker has one token per closure
//! context (`TokKind::Func(f, ctx)`). When its recursive call is a plain
//! call through a variable that holds several closures of it (here `cur`,
//! assigned once per maker run; in three.js the `WebGLShadowMap`
//! `renderObject` recursion), a fold on the token alone lets the chain hold
//! each token once, so the runs are the permutations of the tokens (c08: an
//! endless fill, OOM). Folded on the function, each token runs once per
//! program site.

fn runs_of(src: &str, name: &str) -> usize {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &hir)], false, false);
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    g.m.sum
        .insts
        .iter()
        .filter(|i| g.m.funcs[i.f as usize].name.contains(name))
        .count()
}

fn walk_runs(n: usize) -> usize {
    let sets: String = (0..n).map(|i| format!("cur = Maker({i}); ")).collect();
    let src = format!(
        "let cur: any = undefined;\n\
         function Maker(tag: number) {{\n\
           function walk(o: any): number {{ let s = tag; for (const c of o.kids) s += cur(c); return s; }}\n\
           return walk;\n\
         }}\n\
         {sets}\n\
         const root: any = JSON.parse(process.argv[2] ?? \"{{}}\");\n\
         console.log(cur(root));\n"
    );
    runs_of(&src, "walk")
}

/// The program site `cur(root)` runs each of the `n` closures of `walk`;
/// the recursive `cur(c)` reaches all `n` and folds onto that site: `n`
/// runs (a fold by token alone: 39 for n=3, 3165 for n=5).
#[test]
fn a_recursion_over_many_closures_of_one_function_folds_per_site() {
    for n in [3, 5] {
        let runs = walk_runs(n);
        eprintln!("NESTED-FOLD n={n} walk_runs={runs}");
        assert!(runs >= n, "n={n}: the site runs each closure (got {runs})");
        assert!(runs <= n * n, "n={n}: runs={runs} > {}", n * n);
    }
}

/// `layers` functions that each call the next one from two sites: the runs of
/// all of them, which a chain of sites per run makes 2^(layers + 1) - 1. They are
/// closures, as in a module wrapper.
fn layer_runs(layers: usize) -> usize {
    let mut src = String::from("const seed: any = JSON.parse(process.argv[2] ?? \"[1]\");\n");
    src += "(function () {\n";
    src += &format!("function layer{layers}(o: any): any {{ return [o]; }}\n");
    for i in (0..layers).rev() {
        let next = i + 1;
        src += &format!(
            "function layer{i}(o: any): any {{ return [layer{next}(o), layer{next}([o])]; }}\n"
        );
    }
    src += "console.log(layer0(seed));\n})();\n";
    runs_of(&src, "layer")
}

/// A few layers keep a run per chain of sites. Many layers do not: the chains
/// double with each one, and the runs stay under a bound linear in the program.
#[test]
fn runs_per_chain_of_sites_are_bounded() {
    let few = layer_runs(5);
    assert_eq!(few, 63, "a run per chain of sites");
    for layers in [14, 18] {
        let runs = layer_runs(layers);
        assert!(runs < 1500, "{layers} layers: {runs} runs");
    }
}
