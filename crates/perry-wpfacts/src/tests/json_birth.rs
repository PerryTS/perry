//! A `JSON.parse` result born per run of the body that parses it
//! (`summary/build.rs` `literal_births`) holds what every parse result
//! holds: the nested objects and arrays of its tree (ECMA-262 25.5.1
//! ParseJSON), not the tree's primitives alone. Generation puts those
//! nested tokens into the result's fields itself, without a writer node, so
//! a born result starts with them as it starts with the primitives.
//! Without them a property of a nested object reads as the `undefined` of a
//! primitive's missing property, and every branch on it is folded.

use super::*;

/// A body that parses, with one program call site per `calls` entry, each in
/// its own function: the body is summarized and its results are per run.
fn parse_runs(body: &str, tail: &str) -> String {
    format!(
        "export {{}};\nfunction make(text: string): any {{ {body} }}\n\
         function one(t: string) {{ const r = make(t); {tail} }}\n\
         function two(t: string) {{ const r = make(t); {tail} }}\n\
         one(process.argv[2]); two(process.argv[3]);\n"
    )
}

/// Every read of `key` sees a nested object of the parse among its
/// receivers (or an unknown value).
fn sees_nested(src: &str, cfg: FactsConfig, key: &str) {
    let pf = facts_with(src, cfg);
    let reads: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
    assert!(!reads.is_empty(), "site {key} in\n{}", pf.dump_text());
    for s in reads {
        assert!(
            s.top || s.receivers.iter().any(|r| r.contains("json#")),
            "{key}: {:?}\n{}",
            s.receivers,
            pf.dump_text()
        );
    }
}

/// vscode-textmate's grammar list: the parsed entries go into a Map a
/// closure of the same run reads.
/// node (argv `[{"id":"a","list":["x"]}]`): prints `["x"]`.
const THROUGH_A_MAP: &str =
    "const m = new Map<string, any>(); const list: any[] = JSON.parse(text); \
     for (const g of list) m.set(g.id, g); \
     return { get: (s: string) => { const g = m.get(s); return g ? g.list : undefined; } };";

#[test]
fn an_element_of_a_per_run_parse_is_an_object() {
    let src = parse_runs(
        THROUGH_A_MAP,
        "const v = r.get(\"a\"); if (v) console.log(v);",
    );
    sees_nested(&src, FactsConfig::default(), "list");
}

/// The same in the finite fallback domain.
#[test]
fn an_element_of_a_per_run_parse_is_an_object_in_the_fallback() {
    let src = parse_runs(
        THROUGH_A_MAP,
        "const v = r.get(\"a\"); if (v) console.log(v);",
    );
    let cfg = FactsConfig {
        max_pts: Some(8),
        ..FactsConfig::default()
    };
    sees_nested(&src, cfg, "list");
}

/// A named field of a per-run parse result, read in a closure of the run.
/// node (argv `{"first":{"list":[1]}}`): `r.get()` is `[1]`.
#[test]
fn a_field_of_a_per_run_parse_is_an_object() {
    let src = parse_runs(
        "const j: any = JSON.parse(text); return { get: () => { const g = j.first; return g ? g.list : undefined; } };",
        "const v = r.get(); if (v) console.log(v);",
    );
    sees_nested(&src, FactsConfig::default(), "list");
}

/// With JSON position classes the nested tokens are the root's classes.
#[test]
fn an_element_of_a_per_run_parse_is_an_object_with_positions() {
    let src = parse_runs(
        THROUGH_A_MAP,
        "const v = r.get(\"a\"); if (v) console.log(v);",
    );
    let cfg = FactsConfig {
        json_positions: true,
        ..FactsConfig::default()
    };
    sees_nested(&src, cfg, "list");
}
