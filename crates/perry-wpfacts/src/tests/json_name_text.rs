//! R-JSON-NAME-TEXT: a child of a JSON object has a position class of its
//! own only under a name the program text names (`crate::json_names`).
//! Under any other name (a key the program composes, a name the solver
//! asks by itself) it is a member of its parent's wildcard class, the class
//! a reader of the unnamed keys holds for the same object. ParseJSON
//! (ECMA-262 25.5.1) makes every object of the result fresh at one tree
//! position, so every partition by path is sound; this one does not grow
//! with the names the solver asks for.
use super::*;

const HEAD: &str = "class M { go() { return 1; } }
const j: any = JSON.parse(process.argv[2]);
const h: string = process.argv[3] ? \"a\" : \"b\";
const g: string = process.argv[4] ? \"d\" : \"e\";
";

/// The `.go` call sites hold a receiver of class M (or ⊤).
fn reaches_with(src: &str, sabotage: Option<&str>) -> bool {
    let pf = facts_with(
        &format!("{HEAD}{src}"),
        FactsConfig {
            sabotage: sabotage.map(str::to_string),
            ..FactsConfig::default()
        },
    );
    let v: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "go" && s.is_call)
        .collect();
    assert!(!v.is_empty(), "no .go call\n{}", pf.dump_text());
    v.iter()
        .any(|s| s.top || s.receivers.iter().any(|r| r.ends_with(":M")))
}

fn reaches(src: &str) -> bool {
    reaches_with(src, None)
}

fn names_of(src: &str) -> crate::pts::FxHashSet<Box<str>> {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    crate::json_names::text_names(&[("t.ts", &hir)])
}

/// The set is the text's: a body no call reaches names its keys too, so
/// the set does not depend on what the solve has walked.
#[test]
fn the_text_names_member_literal_and_pattern_keys() {
    let n = names_of(
        "function never(o: any) { return o.zq; }
         class C { #priv = 1; get(): number { return this.#priv; } }
         const o: any = { lit: 1, \"quoted key\": 2 };
         const { pat, ...rest } = o;
         o.set = 1;
         o.upd++;
         o.call();
         const K = \"computed\";
         o[K];
         o[7];
         \"inlit\" in o;
         const t = `head${o}tail`;
         const s: string = process.argv[2] ? \"a\" : \"b\";
         o[s + \"c\"];",
    );
    for k in [
        "zq",
        "lit",
        "quoted key",
        "pat",
        "set",
        "upd",
        "call",
        "computed",
        "7",
        "inlit",
        "head",
        "tail",
        "a",
        "b",
        "c",
    ] {
        assert!(n.contains(k), "{k} is named by the text");
    }
    for k in ["ac", "bc", "priv", "#priv", "anchor", "toFixed"] {
        assert!(!n.contains(k), "{k} is no name of the text");
    }
}

/// A store under a composed name is read back under the same composed
/// name: the field of a name outside the text holds the wildcard class.
#[test]
fn a_composed_name_reads_what_it_stored() {
    assert!(reaches("j[h + \"c\"].x = new M(); j[h + \"c\"].x.go();"));
}

/// Negative control: the field of a name outside the text holds no child
/// of the parse, so the store has no receiver.
#[test]
fn sabotage_a_name_outside_the_text_reads_nothing() {
    assert!(!reaches_with(
        "j[h + \"c\"].x = new M(); j[h + \"c\"].x.go();",
        Some("jsonnametext")
    ));
    assert!(!reaches_with(
        "for (const k in j) j[k].x = new M(); j[h + \"c\"].x.go();",
        Some("jsonnametext")
    ));
}

/// The child under a name outside the text and the child a for-in finds
/// are one object: a store through either is read through the other.
#[test]
fn a_composed_name_and_an_enumerated_key_meet() {
    assert!(reaches(
        "j[h + \"c\"].x = new M(); for (const k in j) j[k].x.go();"
    ));
    assert!(reaches(
        "for (const k in j) j[k].x = new M(); j[h + \"c\"].x.go();"
    ));
}

/// A child under a text name reached through an enumerated key: the store
/// is read under the name.
#[test]
fn a_store_through_an_enumerated_key_reaches_a_text_name() {
    assert!(reaches("for (const k in j) j[k].x = new M(); j.q.x.go();"));
    assert!(reaches("j.q.x = new M(); for (const k in j) j[k].x.go();"));
}

/// Two names outside the text share the parent's wildcard class.
#[test]
fn control_two_names_outside_the_text_are_one_class() {
    assert!(reaches("j[h + \"c\"].x = new M(); j[g + \"c\"].x.go();"));
}

/// A text name keeps its own class: its child is no child under a name
/// outside the text, in either direction, and two text names stay apart.
#[test]
fn a_text_name_is_apart_from_the_names_outside_the_text() {
    assert!(!reaches("j[h + \"c\"].x = new M(); j.q.x.go();"));
    assert!(!reaches("j.q.x = new M(); j[h + \"c\"].x.go();"));
    assert!(!reaches("j.q.x = new M(); j.r.x.go();"));
    assert!(reaches("j.q.x = new M(); j.q.x.go();"));
}

/// A string literal names a key: `j[K]` with `const K = \"q\"` is `j.q`.
#[test]
fn a_string_literal_key_is_a_text_name() {
    assert!(reaches("const K = \"q\"; j[K].x = new M(); j.q.x.go();"));
    assert!(!reaches(
        "const K = \"q\"; j[K].x = new M(); j[h + \"c\"].x.go();"
    ));
}

/// The wildcard class of a name outside the text is the parent's
/// (R-JSON-WILD-PARENT): the same composed name under two named parents
/// gives two classes, under the same parent one.
#[test]
fn a_name_outside_the_text_is_keyed_by_its_parent() {
    assert!(!reaches(
        "j.p[h + \"c\"].x = new M(); j.q[h + \"c\"].x.go();"
    ));
    assert!(reaches(
        "j.p[h + \"c\"].x = new M(); j.p[g + \"c\"].x.go();"
    ));
}

/// Two parse sites are two trees (25.5.1: fresh objects per call).
#[test]
fn two_parse_sites_stay_apart_under_a_name_outside_the_text() {
    assert!(!reaches(
        "const i: any = JSON.parse(process.argv[2]);
         j[h + \"c\"].x = new M(); i[h + \"c\"].x.go();"
    ));
}

/// An alias the program makes joins the classes through its edge.
#[test]
fn control_a_store_joins_a_text_name_and_a_name_outside() {
    assert!(reaches(
        "j.q = j[h + \"c\"]; j[g + \"c\"].x = new M(); j.q.x.go();"
    ));
    assert!(reaches(
        "j[h + \"c\"] = j.q; j.q.x = new M(); j[h + \"c\"].x.go();"
    ));
}

/// A value the program stores under a name outside the text is read under
/// that name, under an unknown key and by a for-in.
#[test]
fn a_value_stored_under_a_name_outside_the_text_is_read() {
    assert!(reaches("j[h + \"c\"] = new M(); j[h + \"c\"].go();"));
    assert!(reaches(
        "j[h + \"c\"] = new M(); for (const k in j) j[k].go();"
    ));
    assert!(reaches("j[process.argv[5]] = new M(); j[h + \"c\"].go();"));
}
