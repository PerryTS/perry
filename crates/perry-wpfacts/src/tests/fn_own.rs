//! Rule FN-OWN (`ctor_phase::own_keys`): the keys every object of a
//! constructor function owns, written the way decimal.js writes it.

/// The solved model of `src`: its nodes, and whether a read of
/// `constructor` on an instance of `D` is taken from the instance alone.
fn solve(src: &str) -> (usize, bool) {
    let module = perry_parser::parse_typescript(src, "t.js").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.js").expect("lowers");
    let mut g = crate::r#gen::Gen::new(vec![("t.js", &hir)], false, false);
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    let key = g.m.atom("constructor");
    let of_d: Vec<_> = (0..g.m.toks.len() as crate::model::Tok)
        .filter(|&t| {
            matches!(g.m.toks[t as usize], crate::model::TokKind::Obj(tm, _)
                if g.m.tmpls[tm as usize].display == "new t.js:D")
        })
        .collect();
    assert!(!of_d.is_empty(), "no instance of D");
    let own = of_d.iter().all(|&t| g.m.surely_own_data(t, key));
    (g.m.nodes.len(), own)
}

const GUARDED: &str = "function D(v) { var e, x = this; \
     if (!(x instanceof D)) return new D(v); \
     x.constructor = D; x.v = v; }\n";

/// decimal.js in small: `k` methods and `k` helpers that make objects of
/// `x.constructor` and call each other on them. Were `Object` one of those
/// constructors, each object kind it makes would bring a constructor of its
/// own, and the solve would run for minutes.
#[test]
fn methods_that_make_their_own_kind_settle() {
    let k = 8;
    let body: String = (0..k)
        .map(|i| {
            let next = (i + 1) % k;
            format!(
                "function h{i}(x, y) {{ var C = x.constructor, r = new C(x), s = new C(y); \
                 r.v = [s.v]; return y ? h{next}(s, r) : r.m{i}(s); }}\n\
                 P.m{i} = function (y) {{ var x = this, C = x.constructor; y = new C(y); \
                 return h{i}(new C(x.v), y).m{next}(new C(y.v)); }};\n"
            )
        })
        .collect();
    let (nodes, own) = solve(&format!(
        "{GUARDED}var P = {{}};\nD.prototype = P;\n{body}console.log(new D(1).m0(2).v);"
    ));
    assert!(own);
    assert!(nodes < 100_000, "{nodes}");
}

#[test]
fn an_observed_instance_may_lack_the_key() {
    let read = "\nconsole.log(new D(1).constructor);";
    let own = |src: &str| solve(&format!("{src}{read}")).1;
    assert!(own(GUARDED));
    for (why, src) in [
        (
            "a `@@hasInstance` of the program receives `this`",
            "function D(v) { var x = this; if (!(x instanceof H)) x.w = 1; x.constructor = D; }\n\
             class H { static [Symbol.hasInstance](o) { console.log(o.constructor); return true; } }",
        ),
        (
            "the alias is written again",
            "function D(v) { var x = this; if (v) x = v; x.constructor = D; }",
        ),
        (
            "the alias is a parameter: before the declaration it is the argument",
            "function D(x) { x.constructor = D; var x = this; }",
        ),
        (
            "a closure writes the alias",
            "function D(v) { var x = this; (function () { x = v; })(); x.constructor = D; }",
        ),
        (
            "a run leaves before the store",
            "function D(v) { var x = this; if (v) return; x.constructor = D; }",
        ),
        (
            "`this` is handed out before the object that takes its place",
            "var g; function D(v) { var x = this; if (v) { g = x; return new D(0); } x.constructor = D; }\n\
             console.log(g);",
        ),
        (
            "`this` is passed on before the store",
            "function h(o) { console.log(o.constructor); }\n\
             function D(v) { var x = this; h(x); x.constructor = D; }",
        ),
        (
            "a getter the constructor reads",
            "function D(v) { var x = this; x.a; x.constructor = D; }\n\
             D.prototype = { get a() { console.log(this.constructor); return 1; } };",
        ),
    ] {
        assert!(!own(src), "{why}");
    }
}
