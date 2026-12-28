//! R-SHARED-RELAY (reads, `solve/load_relay.rs`): receivers that hold the
//! same set of objects and are read under one key share the own-field
//! edges of the read. The facts are those of the direct solve. Each
//! fixture asserts that a relay really ran (`Stats::load_relays`,
//! `Stats::load_relay_uses`) and compares with
//! `PERRY_FACTS_SABOTAGE=loadrelay` (every read direct).
use super::*;
use crate::model::{Atom, Key, Model, NodeId, Tok};

fn cfg(s: &str) -> FactsConfig {
    FactsConfig {
        sabotage: Some(s.into()),
        ..Default::default()
    }
}

/// The facts in an order-free form. Under a shuffled order the rows of an
/// own field that nothing writes and that is only `undefined` are left
/// out: whether a read makes such a field node before the object is known
/// to be opened depends on the order, in the direct solve as well.
fn free(pf: &ProgramFacts) -> String {
    let all = order_independence::order_free(&pf.dump_text());
    let mut unwritten: Vec<String> = Vec::new();
    if one_at_a_time() {
        for l in all.lines() {
            let w: Vec<&str> = l.split(' ').collect();
            if l.starts_with("F@")
                && l.contains(" slot=- definite=0 ")
                && l.contains(" writers=0/0 kind=undef ")
            {
                unwritten.push(format!(" {}.{} = ", &w[0][2..], w[2]));
            }
        }
    }
    all.lines()
        .filter(|l| !l.starts_with("# load-relays"))
        .filter(|l| {
            let w: Vec<&str> = l.split(' ').collect();
            let row = match l.starts_with("F@") {
                true => format!(" {}.{} = ", &w[0][2..], w[2]),
                false => l.to_string(),
            };
            !unwritten.iter().any(|u| row.contains(u.as_str()))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn one_at_a_time() -> bool {
    std::env::var("PERRY_FACTS_TEST_ORDER").is_ok_and(|o| o == "lifo" || o.starts_with("shuffle"))
}

/// The relay ran in `src`, not under the negative control, and both solves
/// give the same facts.
fn same_facts(src: &str) -> ProgramFacts {
    let pf = facts(src);
    let off = facts_with(src, cfg("loadrelay"));
    assert!(!pf.stats.aborted && !off.stats.aborted);
    assert!(
        one_at_a_time() || (pf.stats.load_relays > 0 && pf.stats.load_relay_uses > 1),
        "the relay did not run: relays {} uses {}",
        pf.stats.load_relays,
        pf.stats.load_relay_uses
    );
    assert_eq!(
        (off.stats.load_relays, off.stats.load_relay_uses),
        (0, 0),
        "the negative control made a relay"
    );
    let (a, b) = (free(&pf), free(&off));
    if a != b {
        let (la, lb): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
        let only_a: Vec<&&str> = la.iter().filter(|l| !lb.contains(l)).take(20).collect();
        let only_b: Vec<&&str> = lb.iter().filter(|l| !la.contains(l)).take(20).collect();
        panic!("facts differ\nrelay only: {only_a:#?}\ndirect only: {only_b:#?}");
    }
    pf
}

/// Four readers per function see one of two sets of three objects.
const HEAD: &str = r#"
class M { f: any = 1; g: any = "gm"; n = "m"; }
class N { f: any = "fn"; g: any = 2; n = "n"; }
class O1 { f: any = true; g: any = null; n = "only1"; }
class O2 { f: any = [1]; g: any = { z: 1 }; n = "only2"; }
const m = new M(), n = new N(), o1 = new O1(), o2 = new O2();
const s1: any[] = [m, n, o1];
const s2: any[] = [m, n, o2];
const k1: string = process.argv[2], k2: string = process.argv[3];
function r(o: any): any { return o.f; }
function rk(o: any, k: string): any { return o[k]; }
function a(i: number) { return [r(s1[i % 3]), rk(s1[i % 3], i % 2 ? "g" : "n")]; }
function b(i: number) { return [r(s2[i % 3]), rk(s2[i % 3], i % 2 ? "g" : "n")]; }
function c(i: number) { return [r(s1[i % 3]), rk(s1[i % 3], i % 2 ? "g" : "f")]; }
function d(i: number) { return [r(s2[i % 3]), rk(s2[i % 3], i % 2 ? "g" : "f")]; }
function e(i: number) { return [r(s1[i % 3]), rk(s1[i % 3], k1)]; }
function f(i: number) { return [r(s2[i % 3]), rk(s2[i % 3], k1)]; }
function g(i: number) { return [r(s1[i % 3]), rk(s1[i % 3], k2)]; }
function h(i: number) { return [r(s2[i % 3]), rk(s2[i % 3], k2)]; }
const out: any[] = [];
for (let i = 0; i < 6; i++) { out.push(a(i), b(i), c(i), d(i), e(i), f(i), g(i), h(i)); }
"#;

const TAIL: &str = r#"
for (const v of out) console.log(typeof v[0], typeof v[1]);
"#;

#[test]
fn readers_of_one_set_share_the_own_fields() {
    same_facts(&format!("{HEAD}{TAIL}"));
}

/// (a) A field grows after the relay was made, and (d) a field is first
/// written after it: every reader sees the later values.
#[test]
fn a_field_grows_and_a_field_is_made_after_a_use() {
    same_facts(&format!(
        r#"{HEAD}
m.f = Symbol("late"); n.g = 10n; (o1 as any).x3 = "new key"; (o2 as any).late = () => 1;
for (let i = 0; i < 6; i++) {{ out.push(a(i), b(i), e(i), f(i)); }}
{TAIL}"#
    ));
}

/// The receivers' set grows after a relay was used: the grown set is
/// another name.
#[test]
fn the_set_grows_after_a_use() {
    same_facts(&format!(
        r#"{HEAD}
class Late {{ f: any = 7n; g: any = Symbol("s"); n = "late"; }}
const late = new Late();
s1.push(late); s2.push(late);
for (let i = 0; i < 8; i++) {{ out.push(a(i), b(i), c(i), d(i), e(i), f(i)); }}
{TAIL}"#
    ));
}

/// (b) Readers inside a guard, a try region and a branch on the value
/// read; a getter on the chain runs per receiver and throws into each
/// reader's own region.
#[test]
fn guards_regions_and_a_getter_on_the_chain() {
    same_facts(&format!(
        r#"{HEAD}
class P {{ get q(): any {{ if (out.length > 3) throw new Error("getter"); return 5; }} }}
class Q extends P {{ f: any = "q"; g: any = 0; n = "q"; }}
const q = new Q(); s1.push(q); s2.push(q);
function t1(o: any): any {{ try {{ return o.q; }} catch (err) {{ return String(err); }} }}
function t2(o: any): any {{ try {{ return o["q"]; }} catch (err) {{ return 1; }} }}
function gd(o: any): any {{ if (o && typeof o.f === "string") return o.f; return o.g ? o.g : o.n; }}
for (let i = 0; i < 8; i++) {{ out.push([t1(s1[i % 4]), t2(s2[i % 4])], [gd(s1[i % 4]), gd(s2[i % 4])], a(i), b(i), c(i), d(i)); }}
{TAIL}"#
    ));
}

/// (c) An Array, a Proxy, a function and a frozen object beside the plain
/// objects; an accessor defined on one object and one object made a
/// prototype after the relay was used.
#[test]
fn other_objects_in_the_set_and_objects_that_change_later() {
    same_facts(&format!(
        r#"{HEAD}
const arr: any = [1, 2]; arr.f = "arr";
const px: any = new Proxy({{ f: "target" }}, {{ get(t: any, k: any) {{ return k === "f" ? "trap" : t[k]; }} }});
function fn1() {{}} (fn1 as any).f = "fn";
s1.push(arr, px, fn1, Object.freeze({{ f: "frozen", g: 1, n: 2 }}));
s2.push(arr, px, fn1);
for (let i = 0; i < 14; i++) {{ out.push(a(i), b(i), c(i), d(i), e(i), f(i), g(i), h(i)); }}
Object.defineProperty(m, "f", {{ get() {{ return "accessor"; }}, configurable: true }});
Object.setPrototypeOf(o1, n);
const child = Object.create(o2); s1.push(child);
for (let i = 0; i < 16; i++) {{ out.push(a(i), b(i), c(i), d(i), e(i), f(i), g(i), h(i)); }}
{TAIL}"#
    ));
}

/// (e) A deleted key and a key that is surely present; (f) reads through
/// accessors and keyed reads joined per receiver.
#[test]
fn deleted_keys_present_keys_and_per_receiver_labels() {
    same_facts(&format!(
        r#"{HEAD}
delete (m as any).g; delete (o1 as any)["f"];
class A1 {{ _v = 1; get f(): any {{ return this._v; }} g: any = "a1"; n = "a1"; }}
class A2 {{ _v = "s"; get f(): any {{ return this._v; }} g: any = "a2"; n = "a2"; }}
const a1 = new A1(), a2 = new A2(); s1.push(a1, a2); s2.push(a1, a2);
const keys = ["f", "g", "n"];
function jk(o: any, i: number): any {{ return o[keys[i % 3]]; }}
for (let i = 0; i < 12; i++) {{ out.push(a(i), b(i), c(i), d(i), [jk(s1[i % 5], i), jk(s2[i % 5], i)], [jk(s1[i % 5], i + 1), jk(s2[i % 5], i + 1)]); }}
for (const k in m) out.push([k, (m as any)[k]]);
{TAIL}"#
    ));
}

/// A name applied once makes no relay and costs the direct solve's work.
#[test]
fn a_name_used_once_is_direct() {
    let src = r#"
class M { f: any = 1; } class N { f: any = "s"; }
const s: any[] = [new M(), new N()];
function r(o: any): any { return o.f; }
console.log(r(s[Date.now() % 2]));
"#;
    let (pf, off) = (facts(src), facts_with(src, cfg("loadrelay")));
    assert_eq!((pf.stats.load_relays, pf.stats.load_relay_uses), (0, 0));
    assert_eq!(free(&pf), free(&off));
}

/// Two objects reach every reader after its first application: the
/// readers' second application covers that part only, makes a relay of it
/// and takes it; each reader has both late objects' fields.
#[test]
fn a_part_that_arrives_later_is_shared_too() {
    let pf = same_facts(&format!(
        r#"{HEAD}
class L1 {{ f: any = 7n; g: any = Symbol("s"); n = "late1"; }}
class L2 {{ f: any = () => 2; g: any = [3]; n = "late2"; }}
s1.push(new L1(), new L2()); s2.push(s1[3], s1[4]);
for (let i = 0; i < 10; i++) {{ out.push(a(i), b(i), c(i), d(i), e(i), f(i), g(i), h(i)); }}
{TAIL}"#
    ));
    assert!(
        one_at_a_time() || pf.stats.load_relay_part_uses > 0,
        "no application of a part took a relay"
    );
}

/// An object that arrives after a reader took the relay of its set is
/// read by that reader: alone (direct) and with a second one (the grown
/// set's relay).
#[test]
fn an_object_after_the_relay_was_taken_is_read() {
    for late in [
        "s1.push(new L1()); s2.push(s1[3]);",
        "s1.push(new L1(), new L1()); s2.push(s1[3], s1[4]);",
    ] {
        let pf = same_facts(&format!(
            r#"{HEAD}
class L1 {{ f: any = 7n; g: any = 8n; n = 9n; }}
for (let i = 0; i < 6; i++) {{ out.push(a(i), b(i), c(i), d(i)); }}
{late}
for (let i = 0; i < 10; i++) {{ out.push(a(i), b(i), c(i), d(i)); }}
for (const v of out) console.log(typeof v[0] === "bigint" ? "late read" : "early");
{TAIL}"#
        ));
        assert!(!pf.stats.aborted);
    }
}

/// Two readers per set, each its own read; every field holds an instance
/// of another class, so `v.z` names the classes that reached the read.
const OWN_SITES: &str = r#"
class VM { z = 1; } class VN { z = 2; } class V1 { z = 3; } class V2 { z = 4; }
class M { f: any = new VM(); } class N { f: any = new VN(); }
class O1 { f: any = new V1(); } class O2 { f: any = new V2(); }
const m = new M(), n = new N(), o1 = new O1(), o2 = new O2();
const s1: any[] = [m, n, o1];
const s2: any[] = [m, n, o2];
function a1(i: number) { const o = s1[i % 3]; const v = o.f; return v.z; }
function b1(i: number) { const o = s2[i % 3]; const v = o.f; return v.z; }
function a2(i: number) { const o = s1[i % 3]; const v = o.f; return v.z; }
function b2(i: number) { const o = s2[i % 3]; const v = o.f; return v.z; }
function a3(i: number) { const o = s1[i % 3]; const v = o.f; return v.z; }
function b3(i: number) { const o = s2[i % 3]; const v = o.f; return v.z; }
for (let i = 0; i < 6; i++) { console.log(a1(i), b1(i), a2(i), b2(i), a3(i), b3(i)); }
"#;

#[test]
fn each_reader_gets_its_own_sets_fields() {
    same_facts(OWN_SITES);
}

/// The negative controls: with the set left out of the name, a reader
/// that is not asked for a confirmation (`-noconfirm`), or not for the
/// sources it did not confirm (`-nocheck`), gets the other set's fields.
#[test]
fn an_unconfirmed_relay_changes_the_facts() {
    if one_at_a_time() {
        return;
    }
    let off = facts_with(OWN_SITES, cfg("loadrelay"));
    for s in ["loadrelay-noconfirm", "loadrelay-nocheck"] {
        let bad = facts_with(OWN_SITES, cfg(s));
        assert!(bad.stats.load_relays > 0);
        assert_ne!(free(&off), free(&bad), "{s} changed nothing");
    }
}

/// A solved program with three plain objects, and reads made by hand on it
/// (`apply`), so that the order of the applications is the test's.
struct Hand {
    m: Model,
    key: Atom,
    objs: Vec<Tok>,
    vals: Vec<Tok>,
    recv: NodeId,
}

impl Hand {
    fn new(sabotage: u8) -> Self {
        let src = r#"
const a = { ka: 1, h: { va: 1 } }, b = { kb: 1, h: { vb: 1 } }, c = { kc: 1, h: { vc: 1 } };
console.log(a.ka, a.h.va, b.kb, b.h.vb, c.kc, c.h.vc);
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
        m.load_relay_sabotage = sabotage;
        // Each object, and what its field `h` holds.
        let key = m.atom("h");
        let (mut objs, mut vals) = (Vec::new(), Vec::new());
        for k in ["ka", "kb", "kc"] {
            let a = m.atom(k);
            let tm = m
                .tmpls
                .iter()
                .position(|t| t.birth_keys.first() == Some(&a));
            let toks = m.tmpl_toks(tm.expect("the literal") as u32);
            let held = |t: &Tok| {
                let f = m.fields.get(&(*t, key))?;
                let v = m.nodes[*f as usize].pts.to_sorted();
                (v.len() == 1).then(|| (*t, v[0]))
            };
            let (o, v) = toks
                .iter()
                .find_map(held)
                .expect("the object's field holds one object");
            objs.push(o);
            vals.push(v);
        }
        let recv = m.node_l("test-recv");
        m.add(recv, &objs, 0);
        m.solve();
        // A relay's name is the id of an interned set.
        let own = std::mem::take(&mut m.nodes[recv as usize].pts);
        m.nodes[recv as usize].pts = m.sets.intern(own);
        Hand {
            m,
            key,
            objs,
            vals,
            recv,
        }
    }

    /// The read `recv.h` into `dst`, applied to the objects `which`.
    fn apply(&mut self, dst: NodeId, which: &[usize]) {
        let mut toks: Vec<Tok> = which.iter().map(|&i| self.objs[i]).collect();
        toks.sort_unstable();
        let outer = self
            .m
            .load_relay_begin(self.recv, dst, crate::delta::Tokens::Slice(&toks));
        for t in toks {
            let src = self.m.field_r(t, self.key);
            self.m.load_relay_edge(t, t, Key::Named(self.key), src, dst);
        }
        self.m.load_relay_end(outer);
    }

    /// Which of the three values reach `dst` in a run whose reach bit is
    /// `run` (`Model::edge_reach`: an edge without a mask is every run's).
    fn reaches(&self, dst: NodeId, run: u64) -> Vec<bool> {
        let flows = |a: NodeId, b: NodeId| {
            self.m.nodes[a as usize].succ.contains(&b)
                && self.m.edge_reach.get(&(a, b)).is_none_or(|r| r & run != 0)
        };
        let relays: Vec<NodeId> = self.m.load_relay_srcs.keys().copied().collect();
        self.objs
            .iter()
            .map(|&o| {
                let f = self.m.fields[&(o, self.key)];
                flows(f, dst) || relays.iter().any(|&x| flows(f, x) && flows(x, dst))
            })
            .collect()
    }

    fn holds(&mut self, dst: NodeId) -> Vec<bool> {
        self.m.solve();
        let pts = self.m.nodes[dst as usize].pts.to_sorted();
        self.vals.iter().map(|v| pts.contains(v)).collect()
    }
}

/// A relay made of a part of the set, then a reader of the whole set: the
/// object that is not in the relay is read directly. Negative control
/// `loadrelay-nolate`: it is left out.
#[test]
fn an_object_outside_the_relay_is_read_directly() {
    for sabotage in [0, 1, 4] {
        let mut h = Hand::new(sabotage);
        let d: Vec<NodeId> = (0..3).map(|_| h.m.node_l("test-read")).collect();
        h.apply(d[0], &[0, 1]);
        h.apply(d[1], &[0, 1]);
        h.apply(d[2], &[0, 1, 2]);
        assert_eq!(h.m.load_relay_made, (sabotage != 1) as u64);
        assert_eq!(h.m.load_relay_uses, 2 * (sabotage != 1) as u64);
        assert_eq!(h.holds(d[1]), [true, true, false]);
        assert_eq!(h.holds(d[2]), [true, true, sabotage != 4]);
    }
}

/// A reader read one object inside a clause of a switch (its edge is that
/// clause's run's alone) and the two others outside it: it does not take
/// the relay of all three, and a read made inside a clause makes none.
/// Negative control `loadrelay-noclause`: the masks are not looked at.
#[test]
fn a_read_inside_a_clause_stays_the_clauses() {
    const IN: u64 = 1;
    const OUT: u64 = 2;
    for sabotage in [0, 1, 5] {
        let mut h = Hand::new(sabotage);
        let ok = sabotage != 5;
        let d: Vec<NodeId> = (0..3).map(|_| h.m.node_l("test-read")).collect();
        h.apply(d[0], &[0, 1, 2]);
        h.apply(d[1], &[0, 1, 2]);
        assert_eq!(h.m.load_relay_made, (sabotage != 1) as u64);
        h.m.clause = Some((h.m.cur_fn, IN));
        h.apply(d[2], &[2]);
        h.m.clause = None;
        h.apply(d[2], &[0, 1]);
        assert_eq!(h.reaches(d[2], IN), [true; 3]);
        assert_eq!(h.reaches(d[2], OUT), [true, true, !ok]);

        let mut h = Hand::new(sabotage);
        let d: Vec<NodeId> = (0..3).map(|_| h.m.node_l("test-read")).collect();
        h.apply(d[0], &[0, 1, 2]);
        h.m.clause = Some((h.m.cur_fn, IN));
        h.apply(d[1], &[0, 1, 2]);
        h.m.clause = None;
        h.apply(d[2], &[0, 1, 2]);
        assert_eq!(h.reaches(d[1], OUT), [false; 3]);
        assert_eq!(h.reaches(d[2], OUT), [ok; 3]);
    }
}

/// A relay is no place of the program (`Model::relay_node`): on, off and
/// with the relay as an ordinary node (negative control), what `read` takes
/// from the facts. A one-at-a-time order may bring a reader's objects so that
/// no relay is made: there the equality alone is asserted.
fn three<T>(src: &str, read: impl Fn(&ProgramFacts) -> T) -> [T; 3] {
    ["", "loadrelay", "loadrelay-held"].map(|s| {
        let pf = facts_with(
            src,
            match s {
                "" => FactsConfig::default(),
                s => cfg(s),
            },
        );
        assert!(!pf.stats.aborted);
        assert!(one_at_a_time() || (pf.stats.load_relays > 0) == (s != "loadrelay"));
        read(&pf)
    })
}

/// `method_identity`: a method that is read as a value stays read. (A call
/// `o.m()` takes its callee from the fields, not through a relay.)
#[test]
fn a_method_on_a_relay_is_read() {
    let src = r#"
function mk(i: number) { return { id: i, m(mark: number) { return mark + 1; } }; }
const xs: any[] = [mk(1), { m(mark: number) { return mark; } }, { m(mark: number) { return 2; } }];
function a(i: number) { return xs[i].m; }
function b(i: number) { return xs[i].m; }
function c(i: number) { return xs[i].m; }
console.log(a(0) === b(1), c(2) === a(1), b(2) === c(0));
"#;
    assert_eq!(three(src, |pf| pf.unread_methods.len()), [0, 0, 0]);
}

/// `zero_sign`: the uses of a relay's value are those of its readers.
#[test]
fn a_relay_does_not_observe_a_negative_zero() {
    let src = r#"
class M { f = 0; n = "m"; }
class N { f = 0; n = "n"; }
const m = new M(), n = new N();
const ms: any[] = [m, n];
for (let i = 0; i < 16; i++) { m.f = (i & 2 ? 1 : -1) * (i & 3); n.f = (i & 4 ? 1 : -1) * (i & 3); }
function a(i: number) { return ms[i & 1].f | 0; }
function b(i: number) { return ms[i & 1].f > 0 ? 1 : 0; }
function c(i: number) { return ms[i & 1].f | 0; }
console.log(a(1), b(2), c(3));
"#;
    let [on, off, held] = three(src, |pf| pf.zero_sign_tolerated);
    assert_eq!(on, off);
    assert!(
        one_at_a_time() || held < on,
        "negative control: {held} {on}"
    );
}
