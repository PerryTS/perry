//! Rule R-ITER-DIRECT: an iteration whose iterator only the engine holds (a
//! spread, `Array.from`, a built-in consumer, the steps of a for-of) makes no
//! iterator object for an ordinary Array whose iteration is the intrinsic
//! one (`Cons::RecordEntry`, rule RP2): `%ArrayIteratorPrototype%.next`
//! yields `Get(O, k)` for each `k` below the length (ECMA-262 23.1.5.1),
//! which the consumer reads off the Array itself. Every other value takes
//! the protocol, and so does an Array that stops qualifying later in the
//! solve. `PERRY_FACTS_TEST_ORDER` runs these in the other orders.
use super::*;

fn facts(src: &str, sabotage: Option<&str>) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    let cfg = FactsConfig {
        sabotage: sabotage.map(Into::into),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[(path, &hir)], &cfg);
    assert!(!pf.stats.aborted);
    pf
}

/// The verdicts and receivers of the property sites of `key`, joined.
fn recv(pf: &ProgramFacts, key: &str) -> String {
    let v: Vec<String> = pf
        .sites
        .iter()
        .filter(|s| s.key == key)
        .map(|s| format!("{:?} {:?}", s.verdict, s.receivers))
        .collect();
    eprintln!("ITD {key}: {v:?}");
    assert!(!v.is_empty(), "no site of {key}");
    v.join(" | ")
}

/// May the site's receiver be a `Mark` (an unknown receiver may be anything)?
fn may_be_mark(r: &str) -> bool {
    r.contains("Mark") || r.contains("TOP")
}

/// How the consumers read what iterating `v` yields.
const USES: [&str; 5] = [
    "for (const x of [...v]) { out(x.wq); }",
    "out(([...v][0] as any).wq);",
    "take(...v);",
    "new Taker(...v);",
    "for (const x of Array.from(v) as any[]) { out(x.wq); }",
];

fn program(source: &str, usage: &str) -> String {
    format!(
        "function out(x: any) {{ console.log(x); }}\n\
         function take(a: any) {{ out(a.wq); }}\n\
         class Taker {{ constructor(a: any) {{ out(a.wq); }} }}\n\
         class Mark {{ wq = 1; }}\n\
         class Plain {{ wq = 2; }}\n\
         {source}\n\
         function run(v: any) {{ {usage} }}\n\
         run(src);\n"
    )
}

/// Every value whose iteration is not the intrinsic one of an ordinary
/// Array: what its own protocol yields (a `Mark`) reaches the consumer.
const PROTOCOL: [(&str, &str); 9] = [
    (
        "subclass",
        "class Sub extends Array { *[Symbol.iterator](): any { yield new Mark(); } }\n\
         const src: any = new Sub(); src.push(new Plain());",
    ),
    (
        "own iterator",
        "const src: any = [new Plain()];\n\
         src[Symbol.iterator] = function* () { yield new Mark(); };",
    ),
    (
        "defined iterator",
        "const src: any = [new Plain()];\n\
         Object.defineProperty(src, Symbol.iterator, { value: function* () { yield new Mark(); } });",
    ),
    (
        "other prototype",
        "const src: any = [new Plain()];\n\
         Object.setPrototypeOf(src, { *[Symbol.iterator]() { yield new Mark(); } });",
    ),
    (
        "generator",
        "function* g() { yield new Mark(); }\nconst src: any = g();",
    ),
    (
        "iterable object",
        "const src: any = { *[Symbol.iterator]() { yield new Mark(); } };",
    ),
    ("Set", "const src: any = new Set([new Mark()]);"),
    (
        "Map values",
        "const src: any = new Map([[1, new Mark()]]).values();",
    ),
    (
        "Proxy",
        "const src: any = new Proxy([new Plain()], { get(t: any, k: any) {\n\
           return k === Symbol.iterator ? function* () { yield new Mark(); } : t[k]; } });",
    ),
];

#[test]
fn a_value_with_another_iteration_takes_the_protocol() {
    for (name, source) in PROTOCOL {
        for usage in USES {
            let r = recv(&facts(&program(source, usage), None), "wq");
            assert!(may_be_mark(&r), "{name}: {usage}: {r}");
        }
    }
}

/// The elements of an ordinary Array, of a rest array, of `arguments` and of
/// an Array method's result: read whatever arm they take.
#[test]
fn the_elements_of_every_array_reach_the_consumer() {
    for source in [
        "const src: any = [new Mark()];",
        "const src: any = [...[new Mark()]];",
        "const src: any = ((...r: any[]) => r)(new Mark());",
        "const src: any = (function (_a: any) { return arguments; })(new Mark());",
        "const src: any = [1].map(() => new Mark());",
        "const src: any = new Array(1); src[0] = new Mark();",
        "const src: any = [new Plain()]; src.push(new Mark());",
        "const src: any = [new Plain()]; src[Math.floor(Math.random())] = new Mark();",
    ] {
        for usage in USES {
            let r = recv(&facts(&program(source, usage), None), "wq");
            assert!(r.contains("Mark"), "{source}: {usage}: {r}");
        }
    }
}

/// A Map's entries exist only through the protocol: `el` holds the pair.
#[test]
fn a_map_gives_its_pairs() {
    let r = recv(
        &facts(
            "class Mark { wq = 1; }\n\
             const m = new Map<string, any>([[\"a\", new Mark()]]);\n\
             function vals(x: any) { return [...x].map((el: any) => el[1].wq); }\n\
             console.log(vals(m), vals([[1, new Mark()]]));\n",
            None,
        ),
        "wq",
    );
    assert!(r.contains("Mark"), "{r}");
}

/// A hole is `undefined` (23.1.5.1: Get of an absent index).
#[test]
fn a_hole_is_undefined() {
    let r = recv(
        &facts(&program("const src: any = [, new Mark()];", USES[0]), None),
        "wq",
    );
    assert!(r.contains("undefined") && r.contains("Mark"), "{r}");
}

/// The Array stops qualifying through a function that only runs once the
/// first spread's values are known: the token is released then.
#[test]
fn a_late_own_iterator_opens_the_protocol() {
    let src = "function out(x: any) { console.log(x); }\n\
         class Mark { wq = 1; }\n\
         class Plain { wq = 2; }\n\
         const src: any = [new Plain()];\n\
         const set: any = [(a: any) => { a[Symbol.iterator] = function* () { yield new Mark(); }; }];\n\
         function run(v: any) { for (const x of [...v]) { out(x.wq); } }\n\
         for (const f of [...set]) { f(src); }\n\
         run(src);\n";
    let r = recv(&facts(src, None), "wq");
    assert!(may_be_mark(&r), "{r}");
    let r = recv(&facts(src, Some("iterdirect")), "wq");
    assert!(!may_be_mark(&r), "negative control: {r}");
}

/// The iterator of a written `a[Symbol.iterator]()` / `values()` is a value.
#[test]
fn a_written_iterator_keeps_its_object() {
    for make in ["src[Symbol.iterator]()", "src.values()"] {
        let r = recv(
            &facts(
                &format!(
                    "class Mark {{ wq = 1; }}\nconst src: any = [new Mark()];\n\
                     const it: any = {make};\nconsole.log(it.next().value.wq);\n"
                ),
                None,
            ),
            "wq",
        );
        assert!(r.contains("Mark"), "{make}: {r}");
    }
}

/// The spreads of an ordinary Array make the object tokens that as many
/// literals make; with an own `@@iterator` on it each makes more.
#[test]
fn an_ordinary_array_makes_no_iterator() {
    let tokens = |item: &str, own: &str| {
        let lines: String = (0..8)
            .map(|i| format!("const b{i} = {item}; console.log(b{i}.length);\n"))
            .collect();
        facts(
            &format!("const a: any = [{{ wq: 1 }}];\n{own}{lines}"),
            None,
        )
        .stats
        .tokens
    };
    let (lit, spread) = (tokens("[a[0]]", ""), tokens("[...a]", ""));
    let own = tokens("[...a]", "a[Symbol.iterator] = [][Symbol.iterator];\n");
    eprintln!("ITD tokens: literal {lit} spread {spread} own {own}");
    assert!(spread <= lit + 1, "literal {lit}, spread {spread}");
    assert!(own >= spread + 8, "spread {spread}, own iterator {own}");
}

/// Negative control `PERRY_FACTS_SABOTAGE=iterdirect`: every Array held back,
/// the values of an own `@@iterator`, of another prototype and of a late
/// write are missing.
#[test]
fn sabotage_every_array_held_back() {
    for (name, source) in PROTOCOL {
        if !["own iterator", "defined iterator", "other prototype"].contains(&name) {
            continue;
        }
        for usage in &USES[..2] {
            let r = recv(&facts(&program(source, usage), Some("iterdirect")), "wq");
            assert!(!may_be_mark(&r), "{name}: {usage}: {r}");
        }
    }
}
