//! R-JSON-WILD-PARENT: the wildcard child class of a JSON object (the
//! children under keys no read names) is keyed by the last step of its
//! parent too. ParseJSON (ECMA-262 25.5.1) makes a fresh object for every
//! JSON value, so an object of a parse has one tree position: an unnamed
//! child of `j.nodes` is no unnamed child of `j.nodes[i].extras`, until the
//! program stores one into the other.
//!
//! three.js GLTFLoader: `Object.assign(userData, nodeDef.extras)` and
//! `for (name in nodeDef.extensions) userData.gltfExtensions[name] =
//! nodeDef.extensions[name]` with `nodeDef = json.nodes[i]`. With one
//! wildcard class the store's receiver (a child of `extras`) was the
//! holder of the loop's path (a child of `nodes`), so the for-in path gate
//! opened and the copy read every key through the chain.
use super::*;

const CLASS: &str = "class M { go() { return 1; } }\n";

/// The `.go` call sites hold a receiver of class M (or ⊤).
fn reaches_with(src: &str, sabotage: Option<&str>) -> bool {
    let pf = facts_with(
        &format!("{CLASS}{src}"),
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

/// The loader shape. `h` is an unnamed child of `nodes` (the last key of a
/// for-in), `r` an unnamed child of `extras` (taken by `Object.assign`).
/// The prototype `P` of the copied object has a NON-enumerable `tag`: the
/// copy `r[name] = h.ext[name]` takes it only when it reads the key through
/// the chain, which it must once the store's receiver `r` may be `h` (the
/// path `h.ext` may then change inside the loop). `early` runs before `h`
/// is read, `alias` before the copies.
fn loader(early: &str, alias: &str) -> String {
    format!(
        "const P: any = {{}};
         Object.defineProperty(P, \"tag\", {{ value: new M(), enumerable: false }});
         const j: any = JSON.parse(process.argv[2]);
         function lastNode(o: any): any {{ let v: any; for (const k in o) v = o[k]; return v; }}
         {early}
         const h: any = lastNode(j.nodes);
         Object.setPrototypeOf(h.ext.ext, P);
         {alias}
         const ud: any = {{}};
         Object.assign(ud, j.extras);
         const r: any = ud.g;
         for (const name in h.ext) {{ r[name] = h.ext[name]; }}
         const out: any = Object.create(null);
         out.v = h.tag;
         out.v.go();"
    )
}

#[test]
fn a_child_of_extras_is_no_child_of_nodes() {
    assert!(!reaches(&loader("", "")));
}

/// Negative control: one wildcard class for every parent. The receiver
/// then is a holder of the path and the gate opens.
#[test]
fn sabotage_one_wildcard_class_opens_the_gate() {
    assert!(reaches_with(&loader("", ""), Some("jsonwildparent")));
}

/// The program stores the node into the extras under every key they have:
/// `r` may now BE the node, the copy of key `ext` replaces the loop's path,
/// and the next key is read off the new object's chain. The two classes
/// meet through the store's edge.
#[test]
fn control_a_node_stored_into_the_extras_meets() {
    assert!(reaches(&loader(
        "",
        "for (const k in j.extras) j.extras[k] = h;"
    )));
}

/// The same object reached through both parents, the other way round: a
/// child of extras stored among the nodes and read back as the node.
#[test]
fn control_an_extras_child_stored_among_the_nodes_meets() {
    assert!(reaches(&loader(
        "j.nodes[process.argv[3]] = j.extras[process.argv[4]];",
        ""
    )));
}

/// `u` and `w` take the unnamed children of two objects of one parse
/// (`Object.assign` stores an array's elements by index, so `zz` reads
/// object children only); a store into a child of the first is read from a
/// child of the second only when both are one class.
fn two(first: &str, second: &str, between: &str) -> String {
    format!(
        "const j: any = JSON.parse(process.argv[2]);
         const u: any = {{}};
         Object.assign(u, {first});
         u.zz.x = new M();
         {between}
         const w: any = {{}};
         Object.assign(w, {second});
         w.zz.x.go();"
    )
}

#[test]
fn unnamed_children_of_two_named_parents_are_apart() {
    assert!(!reaches(&two("j.a", "j.b", "")));
    assert!(reaches(&two("j.a", "j.a", "")), "the same parent");
}

#[test]
fn unnamed_children_of_the_root_are_apart_from_a_named_parents() {
    assert!(!reaches(&two("j", "j.a", "")));
    assert!(!reaches(&two("j.a", "j", "")));
    assert!(reaches(&two("j", "j", "")), "the root twice");
}

/// The class is keyed by the parent's LAST step: two parents whose paths
/// end in the same name are one class (the fold of `json_pos`).
#[test]
fn control_parents_with_the_same_last_step_share_the_class() {
    assert!(reaches(&two("j.p.a", "j.q.a", "")));
}

/// A parent that is itself an unnamed child or an array element: one
/// class for all of them.
#[test]
fn control_unnamed_parents_share_the_class() {
    let src = "const j: any = JSON.parse(process.argv[2]);
         const u: any = {};
         for (const k in j.a) Object.assign(u, j.a[k]);
         u.zz.x = new M();
         const w: any = {};
         for (const k in j.b) Object.assign(w, j.b[k]);
         w.zz.x.go();";
    assert!(reaches(src));
}

#[test]
fn control_an_alias_joins_the_classes() {
    assert!(reaches(&two(
        "j.a",
        "j.b",
        "for (const k in j.a) j.b[k] = j.a[k];"
    )));
}

#[test]
fn sabotage_one_class_joins_two_named_parents() {
    assert!(reaches_with(&two("j.a", "j.b", ""), Some("jsonwildparent")));
}
