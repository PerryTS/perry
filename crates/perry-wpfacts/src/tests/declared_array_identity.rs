//! The identity of an array literal in a realm declaration. Its allocation
//! template is keyed by the source call site, the declaration's full name
//! (`Headers.prototype.entries`, never the member alone) and the literal's
//! number in that declaration (`call_effects::site_births::declared_array`).
//! Two declarations a call may run therefore never share a template, though
//! the numbers of each start at 0.

use super::*;
use crate::host::table::HostTable;
use crate::model::{Model, TokKind};
use perry_hir::realm_manifest::RealmEntry;
use std::collections::BTreeSet;

/// The numbers of the array literals in `entry`'s effects, wherever they are.
fn literals(entry: &RealmEntry) -> Vec<usize> {
    format!("{:?}", entry.effects)
        .split("Array { site: ")
        .skip(1)
        .map(|rest| rest.split(',').next().unwrap().parse().unwrap())
        .collect()
}

#[test]
fn every_array_literal_of_the_realm_has_its_own_name_and_number() {
    let mut keys = BTreeSet::new();
    for entry in perry_realm_table::REALM {
        for number in literals(entry) {
            assert!(
                keys.insert((entry.name, number)),
                "{} has two array literals {number}",
                entry.name
            );
        }
    }
    assert!(keys.contains(&("Headers.prototype.entries", 0)), "{keys:?}");
}

/// The test provider with two functions of one member name: `console.error`
/// stores a two-element literal, `Text.error` a one-element literal, both of
/// the same number.
fn host() -> &'static HostTable {
    let effects = |text| perry_realm_gen::realm_source::effects::parse_text(text).unwrap();
    let of_console = effects(
        "{ stores(array(arg(1), arg(2)) -> field(arg(0), left)); returns(prim(undefined)) }",
    );
    let of_text =
        effects("{ stores(array(arg(3)) -> field(arg(0), right)); returns(prim(undefined)) }");
    let mut manifest = include_str!("host_surface/t-dom.json").to_string();
    let mut put = |at: &str, text: String| {
        assert_eq!(manifest.matches(at).count(), 1, "{at}");
        manifest = manifest.replace(at, &text);
    };
    put(
        r#"[{"util_format":{"rest":0}},{"returns":{"prim":["undefined"]}}]"#,
        of_console,
    );
    let text = r#"{"name":"Text","interface":"Text","parent":"perry-realm:Function.prototype","complete":true,"members":["#;
    put(
        text,
        format!(
            r#"{text}{{"key":"error","kind":"method","attributes":7,"length":0,"entry":{{"operation":"kOp_textError"}},"args":[{{"name":"data","idl":"any..."}}],"effects":{of_text},"throws":[]}},"#
        ),
    );
    crate::host::load(&[("t-dom.json", &manifest)], "macos").unwrap()
}

const NAMES: [&str; 2] = ["t-dom:console.error", "t-dom:Text.error"];

const SOURCE: &str = r#"
    const marks = { first: 1, second: 2, third: 3 };
    const target: any = {};
    const owner: any = Math.random() < 0.5 ? console : Text;
    owner.error(target, () => marks.first, () => marks.second, () => marks.third);
    target.left[0]();
"#;

fn solved(host: &'static HostTable) -> Model {
    let _host = crate::host::table::install(Some(host));
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(SOURCE, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.work_exceeded(), "the solve finishes");
    g.m
}

#[test]
fn two_declarations_run_by_one_call_have_their_own_array_lengths() {
    let host = host();
    let numbers = NAMES.map(|name| literals(host.entry(name).expect(name)));
    assert_eq!(numbers[0].len(), 1);
    assert_eq!(numbers[0], numbers[1], "the literals have one number");
    let m = solved(host);
    let mut born: Vec<_> = m
        .site_tmpls
        .iter()
        .filter(|((_, _, _, literal), _)| literal.is_some())
        .map(|(&(site, ..), &t)| {
            let TokKind::Obj(template, _) = m.toks[t as usize] else {
                panic!("a literal is an object");
            };
            (site, m.arr_birth_len[&template])
        })
        .collect();
    born.sort_unstable();
    let lengths: Vec<_> = born.iter().map(|&(_, length)| length).collect();
    assert_eq!(lengths, [1, 2], "one template per declaration");
    assert_eq!(born[0].0, born[1].0, "one call runs both");
}

#[test]
fn two_declarations_run_by_one_call_have_their_own_array_elements() {
    let facts = facts_with(
        SOURCE,
        FactsConfig {
            host: Some(host()),
            ..Default::default()
        },
    );
    let reached = ["first", "second", "third"].map(|key| {
        facts.sites.iter().any(|site| {
            site.key == key
                && !site.is_call
                && !site.receivers.is_empty()
                && site.verdict != Verdict::Dead
        })
    });
    assert_eq!(reached, [true, false, false]);
}
