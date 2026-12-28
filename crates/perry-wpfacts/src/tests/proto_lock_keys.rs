//! DEC 250 (Q2), rule L: the runtime refuses an add on `Object.prototype`
//! and `Function.prototype` and an index add on `Array.prototype`
//! (`builtin_proto::add_locked`, `refuse_index_add`), so a store into ⊤
//! under a number key writes no key a plain object's or an array's chain
//! reads (`members::locked_read` of `NUM_KEY`). A function table called as
//! `table[k](n)` (tsc's `forEachChildTable[node.kind](...)`) then calls
//! only its own fields: `n` stays the program's. The chains the runtime
//! leaves open (a Map's prototype; `constructor`, which the lock exempts)
//! take a write onto the prototype itself.
use super::*;

fn facts_of(src: &str) -> ProgramFacts {
    let path = "main.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "main", &path).expect("lowers");
    let list: Vec<(String, &perry_hir::Module)> = vec![(path, &hir)];
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::compute(&list, &cfg)
}

/// Is the one site of `.v` after `marker` proven?
fn v_proven(src: &str, marker: &str) -> (bool, String) {
    let pf = facts_of(src);
    let at = src.find(marker).expect("marker") as u32;
    let s = pf
        .sites
        .iter()
        .filter(|s| s.key == "v" && s.byte_offset >= at)
        .min_by_key(|s| s.byte_offset)
        .unwrap_or_else(|| panic!("site .v after {marker:?} in\n{}", pf.dump_text()));
    (!matches!(s.verdict, Verdict::No(_)), pf.dump_text())
}

/// `holder` is the receiver of `holder[k](n)`; `store` runs before. `top`
/// is a global under a computed key: unknown, and no unseen module runs
/// (one could replace the global `Map` the arms read).
fn program(holder: &str, store: &str, key: &str) -> String {
    format!(
        "class N {{ v = 1; }}
        const tab: any = {holder};
        const top: any = (globalThis as any)[process.argv[2]];
        {store}
        function run(k: any, n: N): number {{ return tab[k](n); }}
        console.log(run({key}, new N()), run({key}, new N()));"
    )
}

const TABLE: &str = "{ 0: function (n: N) { return /*A*/ n.v; }, 1: (n: N) => n.v + 1 }";
const ARRAY: &str = "[function (n: N) { return /*A*/ n.v; }, (n: N) => n.v + 1]";

/// The fixture: a store into ⊤ under a number key, then a number-key call
/// of a table: the table's own fields are its callees, `n.v` is proven
/// (the lock stack head replayed the store: `n` escaped).
#[test]
fn number_key_top_store_writes_no_locked_chain() {
    for holder in [TABLE, ARRAY] {
        let src = program(holder, "top[0] = 1;", "Math.random() > 0.5 ? 1 : 0");
        let (p, dump) = v_proven(&src, "/*A*/");
        assert!(p, "{holder}: n.v must be proven\n{dump}");
    }
}

/// A computed key may name `constructor`, which the lock exempts: a store
/// into ⊤ under a computed key may have written it, so `tab[k]` may read
/// what was stored there. A stored `1` is not callable (the call throws,
/// nothing receives `n`), and the original `constructor` (`Object`) hands
/// `n` back: `n.v` is proven. Twin: a stored value unknown code holds (⊤)
/// may be the callee, so `n` escapes.
#[test]
fn computed_key_meets_the_exempt_constructor() {
    let key = "String(Math.random())";
    let (p, dump) = v_proven(
        &program(TABLE, "top[String(Math.random())] = 1;", key),
        "/*A*/",
    );
    assert!(
        p,
        "a stored number is not callable: nothing receives n\n{dump}"
    );
    let (p, dump) = v_proven(&program(TABLE, "top[0] = 1;", key), "/*A*/");
    assert!(p, "a number-key ⊤ store writes no `constructor`\n{dump}");
}

/// Twin (soundness of rule M3-CALL): a store under a computed key that may
/// spell `constructor`, which the lock exempts, writes a value unknown code
/// holds (⊤) onto `Object.prototype`; `tab[k]` under a key whose entries
/// include `constructor` calls what was stored there: `n` escapes.
#[test]
fn computed_top_store_of_top_may_write_constructor() {
    let key = "(Math.random() > 0.5 ? \"constructor\" : \"0\")";
    let store = "(Object.prototype as any)[Math.random() > 0.5 ? \"constructor\" : \"x\"] = top;";
    let (p, dump) = v_proven(&program(TABLE, store, key), "/*A*/");
    assert!(
        !p,
        "a computed ⊤ store of ⊤ may write `constructor`\n{dump}"
    );
}

/// HANG3: `String(<Number>)` spells a numeric text only (7.1.17,
/// 6.1.6.1.20), never `constructor`: the ⊤ store of ⊤ under it writes no
/// key the table's locked chain reads, and `tab[String(<Number>)](n)` calls
/// only the table's own fields (rule M3-CALL): `n.v` is proven.
#[test]
fn numeric_text_top_store_of_top_writes_no_constructor() {
    let key = "String(Math.random())";
    let (p, dump) = v_proven(
        &program(TABLE, "top[String(Math.random())] = top;", key),
        "/*A*/",
    );
    assert!(p, "a numeric-text ⊤ store writes no `constructor`\n{dump}");
}

/// Is `N.v` still a number in every instance? A function that runs with an
/// `N` and stores a String there makes it false.
fn v_stays_a_number(src: &str) -> (bool, String) {
    let dump = facts_of(src).dump_text();
    (dump.contains("FACT F2 kind main.ts:N.v = num\n"), dump)
}

const WRITES_V: &str = "(m: any) => { m.v = \"x\"; }";
const UNKNOWN: &str = "(globalThis as any)[process.argv[2]][process.argv[3]]";

/// Soundness arm: a chain the runtime leaves open (a Map's prototype
/// takes adds) reads what a number-key store onto it wrote: the call may
/// run it with `n`, whose `v` it writes. P-N1: a value the analysis does
/// not model is never a built-in prototype, so a store into it is not read.
#[test]
fn open_chain_takes_a_number_key_write_of_its_own() {
    let src = |store: &str| {
        format!(
            "class N {{ v = 1; }}
            {store}
            const mp: any = new Map();
            function run(k: number, n: N): number {{ try {{ mp[k](n); }} catch {{}} return n.v; }}
            console.log(run(Math.random() > 0.5 ? 1 : 0, new N()));"
        )
    };
    for (store, holds) in [
        (format!("(Map as any).prototype[0] = {WRITES_V};"), false),
        (format!("{UNKNOWN}[0] = {WRITES_V};"), true),
        (String::new(), true),
    ] {
        let (num, dump) = v_stays_a_number(&src(&store));
        assert_eq!(num, holds, "{store}\n{dump}");
    }
}

/// NMA3: a function's chain under a named key a store into ⊤ wrote. The
/// prototype-kind predicate (`perry_hir::fn_proto`) says which intrinsic
/// prototype the function object is born with; `%Function.prototype%` is
/// add-locked (with `Object.prototype` past it), so a plain function's,
/// an arrow's and a method's chain reads no written key: the call of
/// `f.go` throws, `n` stays the program's. The async and generator
/// function prototypes take adds: there the call may run what was stored.
fn fn_program(decl: &str, store: &str, call: &str) -> String {
    unseen(&format!(
        "class N {{ v = 1; }}
        const top: any = external();
        {store}
        {decl}
        function run(n: N): number {{ try {{ {call}; }} catch {{}} return /*A*/ n.v; }}
        console.log(run(new N()), run(new N()));"
    ))
}

const PLAIN_FNS: [(&str, &str); 5] = [
    ("function f() { return 1; }", "(f as any).go(n)"),
    ("const f = () => 1;", "(f as any).go(n)"),
    (
        "const f = function () { return 1; };",
        "const g = (f as any).go; g(n)",
    ),
    (
        "class K { m() { return 1; } } const f = new K().m;",
        "(f as any).go(n)",
    ),
    (
        "const o = { m() { return 1; } }; const f = o.m;",
        "(f as any).bind(null)(n)",
    ),
];

#[test]
fn named_top_store_writes_no_plain_function_chain() {
    for (decl, call) in PLAIN_FNS {
        let (p, dump) = v_proven(
            &fn_program(decl, "top.go = 1; top.bind = 1;", call),
            "/*A*/",
        );
        assert!(
            p,
            "{decl}: a plain function's chain is locked, n.v proven\n{dump}"
        );
    }
}

/// Soundness arm: an async, generator or async generator function's chain
/// passes its own intrinsic prototype, which takes adds: the call may run
/// what a store onto it wrote (it writes `n.v`), but not what a store into
/// an unknown value wrote (P-N1).
#[test]
fn async_and_generator_function_chains_stay_open() {
    let src = |decl: &str, store: &str| {
        format!(
            "class N {{ v = 1; }}
            {decl}
            {store}
            function run(n: N): number {{ try {{ (f as any).go(n); }} catch {{}} return n.v; }}
            console.log(run(new N()), run(new N()));"
        )
    };
    for decl in [
        "async function f() { return 1; }",
        "async function f() { await 0; return 1; }",
        "const f = async () => { await 0; return 1; };",
        "function* f() { yield 1; }",
        "function* f() { for (let i = 0; i < 3; i++) yield i; }",
        "async function* f() { yield 1; }",
        "class K { async m() { await 0; return 1; } } const f = new K().m;",
        "class K { *m() { yield 1; } } const f = new K().m;",
    ] {
        for (store, holds) in [
            (
                format!("(Object.getPrototypeOf(f) as any).go = {WRITES_V};"),
                false,
            ),
            (format!("{UNKNOWN}.go = {WRITES_V};"), true),
            (String::new(), true),
        ] {
            let (num, dump) = v_stays_a_number(&src(decl, &store));
            assert_eq!(num, holds, "{decl}: {store}\n{dump}");
        }
    }
}
