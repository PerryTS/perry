//! Rule KEY-REPLAY (`Model::key_replay_memo`): the replay of a computed
//! read's key rule on a key node whose whole set was looked at takes the
//! kept answer. The facts are those of the full replay
//! (`PERRY_FACTS_SABOTAGE=keyreplay`).
use super::*;

fn cfg(s: &str) -> FactsConfig {
    FactsConfig {
        sabotage: Some(s.into()),
        ..Default::default()
    }
}

fn free(pf: &ProgramFacts) -> String {
    order_independence::order_free(&pf.dump_text())
}

/// One key node holds ordinary objects (the key "[object Object]"), an
/// Array, a function, a Proxy, a String object, an object with its own
/// `toString`, a Symbol and a String; many receivers are read under it.
const SRC: &str = r#"
class K1 {} class K2 { x = 1; }
class T { toString() { return "f"; } }
const ks: any[] = [new K1(), new K2(), [1, 2], function () {}, new Proxy({}, {}), new String("g"), new T(), Symbol.iterator, "n"];
class M { f: any = 1; g: any = "gm"; n = "m"; "[object Object]" = "tag-m"; }
class N { f: any = "fn"; g: any = 2; n = "n"; "1,2" = "arr-n"; }
class O { f: any = true; g: any = null; n = "o"; [Symbol.iterator]() { return [][Symbol.iterator](); } }
const s: any[] = [new M(), new N(), new O(), { f: 5n, g: 6n }];
function rk(o: any, k: any): any { return o[k]; }
const out: any[] = [];
for (let i = 0; i < 40; i++) { out.push(rk(s[i % 4], ks[i % 9])); }
class Late { f: any = () => 1; "[object Object]" = "tag-late"; }
s.push(new Late());
class K3 { y = 2; }
ks.push(new K3(), { toString() { return "g"; } });
for (let i = 0; i < 60; i++) { out.push(rk(s[i % 5], ks[i % 11])); }
for (const v of out) console.log(typeof v);
"#;

#[test]
fn a_replay_takes_the_kept_answer() {
    let (pf, off) = (facts(SRC), facts_with(SRC, cfg("keyreplay")));
    assert!(!pf.stats.aborted && !off.stats.aborted);
    assert!(
        one_at_a_time() || pf.stats.key_replays > 0,
        "no replay took the kept answer"
    );
    assert_eq!(off.stats.key_replays, 0);
    let (a, b) = (free(&pf), free(&off));
    if a != b {
        let (la, lb): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
        let only_a: Vec<&&str> = la.iter().filter(|l| !lb.contains(l)).take(20).collect();
        let only_b: Vec<&&str> = lb.iter().filter(|l| !la.contains(l)).take(20).collect();
        panic!("facts differ\nkept answer only: {only_a:#?}\nfull replay only: {only_b:#?}");
    }
}

/// One order of the solve in which the counters and the negative controls
/// are asked for (the facts are asked for in every order).
pub(super) fn one_at_a_time() -> bool {
    std::env::var("PERRY_FACTS_TEST_ORDER").is_ok_and(|o| o == "lifo" || o.starts_with("shuffle"))
}

/// The facts of `src` are those of the full replay.
fn same_facts(src: &str) {
    let (pf, off) = (facts(src), facts_with(src, cfg("keyreplay")));
    assert!(!pf.stats.aborted && !off.stats.aborted);
    assert_eq!(free(&pf), free(&off));
}

/// Three receivers whose field `[KEY]` and field "[object Object]" hold
/// instances of six classes, read under the keys `keys`: the read
/// `v.z` names the classes that reached it.
fn three_receivers(key: &str, keys: &str) -> String {
    format!(
        r#"
class GA {{ z = 1; }} class GB {{ z = 2; }} class GC {{ z = 3; }}
class TA {{ z = 1; }} class TB {{ z = 2; }} class TC {{ z = 3; }}
class K1 {{}} class K2 {{ x = 1; }}
const ks: any[] = [{keys}];
class A {{ {key}: any = new GA(); "[object Object]": any = new TA(); }}
class B {{ {key}: any = new GB(); "[object Object]": any = new TB(); }}
class C {{ {key}: any = new GC(); "[object Object]": any = new TC(); }}
const s: any[] = [new A(), new B(), new C()];
function rk(o: any, k: any): any {{ return o[k]; }}
for (let i = 0; i < 6; i++) {{ const v = rk(s[i % 3], ks[i % 2]); console.log(v && v.z); }}
"#
    )
}

/// A String object, a Symbol object, an object whose prototype is a
/// literal, and plain objects alone as the keys.
#[test]
fn boxed_undecided_and_plain_key_objects() {
    for (key, keys) in [
        ("g", r#"new K1(), new String("g")"#),
        ("[Symbol.iterator]", "new K1(), Object(Symbol.iterator)"),
        (
            "g",
            r#"new K1(), Object.create({ toString() { return "g"; } })"#,
        ),
        ("g", "new K1(), new K2()"),
    ] {
        same_facts(&three_receivers(key, keys));
    }
}

/// One key node and two receivers read under it by hand, so that the
/// order is the test's: `o1` is read under the keys `first`, the keys
/// `later` arrive, `o2` is read (a replay). Does `o2`'s field `g`, and its
/// field "[object Object]", reach that read? Second result: the replays
/// that took the kept answer. (The reads of `absent` walk the prototype
/// chains of the plain key objects: a chain that nothing walked does not
/// decide, and such an object is a general key, not the side node's.)
fn second_receiver(sabotage: u8, first: &[&str], later: &[&str]) -> ([bool; 2], u64) {
    use crate::model::{Cons, Model};
    let src = r#"
class K1 {} class K2 { x = 1; }
const o1 = { r1: 1, g: { g1: 1 }, "[object Object]": { t1: 1 } };
const o2 = { r2: 1, g: { g2: 1 }, "[object Object]": { t2: 1 } };
const ks: any = { keys: 1, plain: new K1(), plain2: new K2(), string: new String("g"),
  symbol: Object(Symbol.iterator), undecided: Object.create({ toString() { return "g"; } }) };
console.log(o1.r1, o1.g.g1, o1["[object Object]"].t1, o2.r2, o2.g.g2, o2["[object Object]"].t2, ks.keys);
console.log(typeof ks.plain, typeof ks.plain2, typeof ks.string, typeof ks.symbol, typeof ks.undecided);
console.log(ks.plain.absent, ks.plain2.absent);
"#;
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &hir)], false, false);
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.m.summarize_and_replay();
    g.m.solve();
    let mut m = g.m;
    assert!(!m.aborted);
    m.key_replay_sabotage = sabotage;
    // The object held by field `f` of the literal whose first key is `k`,
    // and that literal's object.
    let held = |m: &mut Model, k: &str, f: &str| -> (u32, u32) {
        let (a, f) = (m.atom(k), m.atom(f));
        let tm = m
            .tmpls
            .iter()
            .position(|t| t.birth_keys.first() == Some(&a));
        let toks = m.tmpl_toks(tm.expect("the literal") as u32);
        let one = |t: &u32| {
            let n = m.fields.get(&(*t, f))?;
            let v = m.nodes[*n as usize].pts.to_sorted();
            (v.len() == 1).then(|| (*t, v[0]))
        };
        toks.iter()
            .find_map(one)
            .expect("the field holds one object")
    };
    let (o1, _) = held(&mut m, "r1", "g");
    let (o2, g2) = held(&mut m, "r2", "g");
    let (_, t2) = held(&mut m, "r2", "[object Object]");
    let keys = |m: &mut Model, names: &[&str]| -> Vec<u32> {
        names.iter().map(|k| held(m, "keys", k).1).collect()
    };
    let (first, later) = (keys(&mut m, first), keys(&mut m, later));
    let idx = m.node_l("test-key");
    let region = m.node_l("test-region");
    let read = |m: &mut Model, obj: u32| {
        let dst = m.node_l("test-read");
        m.cons(
            idx,
            Cons::IdxKey {
                obj,
                origin: obj,
                prim: 0,
                dst,
                shape: 0,
                region,
            },
        );
        m.solve();
        m.nodes[dst as usize].pts.to_sorted()
    };
    m.add(idx, &first, 0);
    // The first solve interns the key node's set, the second read looks at
    // it whole.
    read(&mut m, o1);
    read(&mut m, o1);
    m.add(idx, &later, 0);
    m.solve();
    let before = m.key_replays;
    let got = read(&mut m, o2);
    (
        [got.contains(&g2), got.contains(&t2)],
        m.key_replays - before,
    )
}

/// Each part of the kept answer decides a value; without it (negative
/// controls 2 to 5) the value is lost: the object that is surely any key
/// (a String object, a Symbol object), the side node, the object whose
/// chain is not decided, the question whether the set is still the same.
#[test]
fn each_part_of_the_kept_answer_is_needed() {
    let any = [true, true];
    let tag = [false, true];
    let none = [false, false];
    let mut wrong = Vec::new();
    for (first, later, facts, sabotage, without) in [
        (&["plain", "string"][..], &[][..], any, 2, tag),
        (&["plain", "symbol"], &[], any, 2, tag),
        (&["plain", "plain2"], &[], tag, 3, none),
        (&["plain", "undecided"], &[], any, 4, tag),
        (&["plain", "plain2"], &["string"], any, 5, tag),
    ] {
        let full = second_receiver(1, first, later);
        let kept = second_receiver(0, first, later);
        let bad = second_receiver(sabotage, first, later);
        // A grown set was not looked at whole: that replay is a full one.
        if full != (facts, 0)
            || kept.0 != facts
            || (kept.1 > 0) != later.is_empty()
            || bad.0 != without
        {
            wrong.push(format!(
                "{first:?} {later:?}: full {full:?}, kept {kept:?}, control {sabotage} {bad:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
