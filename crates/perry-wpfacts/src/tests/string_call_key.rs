//! Rule STRING-CALL (ECMA-262 22.1.1.1): `String(value)` is ToString(value)
//! (7.1.17), the text a template substitution spells: a Number its
//! canonical numeric text (6.1.6.1.20), a Boolean `true` / `false`; a
//! Symbol its SymbolDescriptiveString (20.4.3.3.1), which begins "Symbol(".
//! So `o[String(n)]` names the keys `o[n]` names, not every member name
//! (HANG2: `top[String(Math.random())] = top` over every global wrote
//! every global under every member name). Rule EMPTY-PFX: the entry such a
//! text makes (`"" X s`, rule CONST-AND-PARTS) names the keys of its
//! exclusion entry `X s`, not every key. Sabotage: `PERRY_FACTS_STRING_CALL=0`
//! (any String) fails the String tests; `PERRY_FACTS_EMPTY_PFX=0` fails
//! the Number-text ones.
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

/// Is the one site of `.v` after `/*A*/` proven?
fn a_proven(src: &str) -> (bool, String) {
    let pf = facts_of(src);
    let at = src.find("/*A*/").expect("marker") as u32;
    let s = pf
        .sites
        .iter()
        .filter(|s| s.key == "v" && s.byte_offset >= at)
        .min_by_key(|s| s.byte_offset)
        .unwrap_or_else(|| panic!("site .v after /*A*/ in\n{}", pf.dump_text()));
    (!matches!(s.verdict, Verdict::No(_)), pf.dump_text())
}

const ESCAPE: &str = "(n: any) => new Function(process.argv[4])()(n)";

/// A store under `String(<Number>)` writes a numeric name only: the named
/// method `run` stays the table's own, and `n` stays the program's.
#[test]
fn number_text_key_store_keeps_the_named_method() {
    let src = format!(
        "class N {{ v = 1; }}
        const tab: any = {{ run(n: N) {{ return n.v; }} }};
        tab[String(Math.random())] = {ESCAPE};
        function g(n: N): number {{ tab.run(n); return /*A*/ n.v; }}
        console.log(g(new N()));"
    );
    let (p, dump) = a_proven(&src);
    assert!(p, "String(Number) names no `run`\n{dump}");
}

/// Soundness: `String(<Symbol>)` is a String "Symbol(...)": it may name
/// the key `Symbol(x)`, whose function hands `n` to unknown code.
#[test]
fn symbol_text_key_may_name_its_descriptive_string() {
    let src = format!(
        "class N {{ v = 1; }}
        const o: any = {{ \"Symbol(x)\": {ESCAPE}, a: (n: N) => n.v }};
        function g(n: N): number {{ o[String(Symbol(process.argv[3]))](n); return /*A*/ n.v; }}
        console.log(g(new N()));"
    );
    let (p, dump) = a_proven(&src);
    assert!(!p, "String(Symbol) may spell Symbol(x)\n{dump}");
}

/// HANG3, rule STRING-BOOL (7.1.17: ToString of a Boolean is "true" or
/// "false"): `o[String(b)]` for a boolean `b` reads the two keys `true` and
/// `false` only, never `other`, so `n` stays the program's.
#[test]
fn boolean_text_key_reads_its_two_names() {
    let src = format!(
        "class N {{ v = 1; }}
        const o: any = {{ true: (n: N) => n.v, false: (n: N) => n.v + 1, other: {ESCAPE} }};
        function g(n: N, b: boolean): number {{ o[String(b)](n); return /*A*/ n.v; }}
        console.log(g(new N(), Math.random() > 0.5));"
    );
    let (p, dump) = a_proven(&src);
    assert!(p, "String(Boolean) names only true/false\n{dump}");
}

/// Soundness twin: the key `true` holds the escaping function: it is read.
#[test]
fn boolean_text_key_reads_true() {
    let src = format!(
        "class N {{ v = 1; }}
        const o: any = {{ true: {ESCAPE}, false: (n: N) => n.v + 1, other: (n: N) => n.v }};
        function g(n: N, b: boolean): number {{ o[String(b)](n); return /*A*/ n.v; }}
        console.log(g(new N(), Math.random() > 0.5));"
    );
    let (p, dump) = a_proven(&src);
    assert!(!p, "String(Boolean) may spell true\n{dump}");
}
