//! R-SHARED-RELAY (stores, `solve/store_relay.rs`): receivers that hold the
//! same objects and are stored into at one site under one key share one
//! application of the store per object; each further one is one edge.
//! The facts are those of the direct solve. Each fixture asserts that the
//! relay really ran (`Stats::store_relays`, `Stats::store_relay_uses`) and
//! compares with `PERRY_FACTS_SABOTAGE=storerelay` (every application
//! direct), where no relay is made.
use super::*;

fn direct() -> FactsConfig {
    FactsConfig {
        sabotage: Some("storerelay".into()),
        ..Default::default()
    }
}

/// The relay ran in `src`, not under the negative control, and both solves
/// give the same facts.
fn same_facts(src: &str) -> ProgramFacts {
    let pf = facts(src);
    let off = facts_with(src, direct());
    assert!(!pf.stats.aborted && !off.stats.aborted);
    assert!(
        pf.stats.store_relays > 0 && pf.stats.store_relay_uses > 0,
        "the relay did not run: relays {} uses {}",
        pf.stats.store_relays,
        pf.stats.store_relay_uses
    );
    assert_eq!(
        (off.stats.store_relays, off.stats.store_relay_uses),
        (0, 0),
        "the negative control made a relay"
    );
    let (a, b) = (
        order_independence::order_free(&pf.dump_text()),
        order_independence::order_free(&off.dump_text()),
    );
    if a != b {
        let (la, lb): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
        let only_a: Vec<&&str> = la.iter().filter(|l| !lb.contains(l)).take(20).collect();
        let only_b: Vec<&&str> = lb.iter().filter(|l| !la.contains(l)).take(20).collect();
        panic!("facts differ\nrelay only: {only_a:#?}\ndirect only: {only_b:#?}");
    }
    pf
}

/// Callers that pass members of one array to one storing function: the
/// receivers of `o.f = v` and `o[k] = v` hold the same objects.
const HEAD: &str = r#"
class M { f: any = "init"; g: any = "init"; n = "m"; }
class N { f: any = "init"; g: any = "init"; n = "n"; }
class O1 { f: any = "init"; g: any = "init"; n = "only1"; }
class O2 { f: any = "init"; g: any = "init"; n = "only2"; }
const m = new M(), n = new N(), o1 = new O1(), o2 = new O2();
const s1: any[] = [m, n, o1];
const s2: any[] = [m, n, o2];
function w(o: any, v: any): void { o.f = v; }
function wk(o: any, k: string, v: any): void { o[k] = v; }
function a(i: number) { w(s1[i % 3], 100 + i); wk(s1[i % 3], "g", 100 + i); }
function b(i: number) { w(s2[i % 3], "str" + i); wk(s2[i % 3], "g", "str" + i); }
function c(i: number) { w(s1[i % 3], 200 + i); wk(s1[i % 3], "g", 200 + i); }
function d(i: number) { w(s2[i % 3], "more" + i); wk(s2[i % 3], "g", "more" + i); }
for (let i = 0; i < 6; i++) { a(i); b(i); c(i); d(i); }
"#;

const TAIL: &str = r#"
console.log(typeof o1.f, typeof o1.g, typeof o2.f, typeof o2.g);
for (const o of [m, n, o1, o2]) console.log(o.n, o.f, o.g);
"#;

#[test]
fn receivers_of_one_set_share_one_application() {
    same_facts(&format!("{HEAD}{TAIL}"));
}

/// Two sets that differ in one object: what only the users of one set
/// store never reaches the other set's own object.
#[test]
fn a_relay_holds_its_own_set_only() {
    let pf = same_facts(&format!("{HEAD}{TAIL}"));
    let dump = pf.dump_text();
    let field = |tmpl: &str| {
        let mut on = false;
        for l in dump.lines() {
            if l.starts_with("T ") {
                on = l.split(' ').nth(1).is_some_and(|n| n.contains(tmpl));
            } else if on && l.trim_start().starts_with("F f ") {
                return l.to_string();
            }
        }
        panic!("no field f of {tmpl}\n{dump}")
    };
    // `O1.f` holds the initial string and numbers, `O2.f` strings only.
    assert_ne!(
        field("O1").replace("O1", ""),
        field("O2").replace("O2", ""),
        "{dump}"
    );
}

/// The receivers' set grows after a relay was used: the relay grows by the
/// object every user holds.
#[test]
fn the_set_grows_after_a_use() {
    same_facts(&format!(
        r#"{HEAD}
class Late {{ f: any = "init"; g: any = "init"; n = "late"; }}
const late = new Late();
s1.push(late); s2.push(late);
for (let i = 0; i < 8; i++) {{ a(i); b(i); c(i); d(i); }}
console.log(late.f, late.g);
{TAIL}"#
    ));
}

/// The source grows after a use: the edge into the relay carries it.
#[test]
fn the_source_grows_after_a_use() {
    same_facts(&format!(
        r#"{HEAD}
class V1 {{ one = 1; }}
class V2 {{ two = 2; }}
const vals: any[] = [new V1()];
function e(i: number) {{ w(s1[i % 3], vals[i % vals.length]); wk(s1[i % 3], "g", vals[i % vals.length]); }}
function f(i: number) {{ w(s1[i % 3], vals[0]); wk(s1[i % 3], "g", vals[0]); }}
for (let i = 0; i < 6; i++) {{ e(i); f(i); }}
vals.push(new V2());
for (let i = 0; i < 6; i++) {{ e(i); f(i); }}
console.log(o1.f.one, o1.g.two);
{TAIL}"#
    ));
}

/// Both: the set and the source grow after a use.
#[test]
fn the_set_and_the_source_grow_after_a_use() {
    same_facts(&format!(
        r#"{HEAD}
class Late {{ f: any = "init"; g: any = "init"; n = "late"; }}
class V1 {{ one = 1; }}
class V2 {{ two = 2; }}
const vals: any[] = [new V1()];
function e(i: number) {{ w(s1[i % s1.length], vals[i % vals.length]); wk(s2[i % s2.length], "g", vals[i % vals.length]); }}
function f(i: number) {{ w(s1[i % s1.length], vals[0]); wk(s2[i % s2.length], "g", vals[0]); }}
for (let i = 0; i < 6; i++) {{ e(i); f(i); }}
const late = new Late();
s1.push(late); s2.push(late); vals.push(new V2());
for (let i = 0; i < 8; i++) {{ e(i); f(i); a(i); b(i); }}
console.log(late.f, late.g);
{TAIL}"#
    ));
}

/// The set holds a setter on the chain, an inherited setter, a throwing
/// setter, a frozen object and a Proxy: the setters run with every user's
/// value, the Proxy's trap is every user's own.
#[test]
fn setters_a_frozen_object_and_a_proxy_in_the_set() {
    same_facts(
        r#"
const log: string[] = [];
class Plain { k: any = 0; name = "plain"; }
class WithSetter { _k: any = 0; name = "setter";
  set k(v: any) { log.push("set:" + typeof v); this._k = v; }
  get k(): any { return this._k; } }
class Child extends WithSetter { name = "child"; }
const frozen: any = Object.freeze({ k: "frozen", name: "frozen" });
const target: any = { k: 0, name: "target" };
const prox: any = new Proxy(target, { set(t: any, p: any, v: any) { log.push("trap:" + String(p)); t[p] = v; return true; } });
const thrower: any = { name: "thrower", set k(v: any) { if (v === "boom") throw new Error("boom " + v); } };
const all: any[] = [new Plain(), new WithSetter(), new Child(), frozen, prox, thrower];
function pick(i: number): any { return all[i % all.length]; }
function store(o: any, v: any): void { o.k = v; }
function storeK(o: any, key: string, v: any): void { o[key] = v; }
function r1(i: number) { try { store(pick(i), i); } catch (e: any) { log.push("r1:" + e.message); } }
function r2(i: number) { try { store(pick(i), "boom"); } catch (e: any) { log.push("r2:" + e.message); } }
function r3(i: number) { try { storeK(pick(i), "k", { i }); } catch (e: any) { log.push("r3:" + e.message); } }
for (let i = 0; i < 12; i++) { r1(i); r2(i); r3(i); }
for (const o of [all[0], all[1], all[2], frozen, target]) console.log(o.name, JSON.stringify(o.k));
console.log(log.join(" "));
"#,
    );
}

/// An object of a relay loses its plain form after the relay was used: a
/// setter is defined on its prototype, another is frozen, and a Proxy and
/// an Array join the set.
#[test]
fn a_setter_a_freeze_and_a_proxy_arrive_after_a_use() {
    same_facts(&format!(
        r#"{HEAD}
const seen: any[] = [];
Object.defineProperty(M.prototype, "h", {{ set(this: any, v: any) {{ seen.push(v); }}, configurable: true }});
function wh(o: any, v: any): void {{ o.h = v; }}
function g1(i: number) {{ wh(s1[i % s1.length], {{ g1: i }}); }}
function g2(i: number) {{ wh(s1[i % s1.length], "g2"); }}
for (let i = 0; i < 6; i++) {{ g1(i); g2(i); }}
Object.defineProperty(N.prototype, "f", {{ set(this: any, v: any) {{ seen.push(v); }}, configurable: true }});
Object.defineProperty(N.prototype, "h", {{ set(this: any, v: any) {{ seen.push([v]); }}, configurable: true }});
Object.freeze(o1);
const px: any = new Proxy(o2, {{ set(t: any, p: any, v: any) {{ seen.push(p); t[p] = v; return true; }} }});
s1.push(px); s2.push(px); s1.push([1, 2]); s2.push([3]);
for (let i = 0; i < 10; i++) {{ a(i); b(i); c(i); d(i); g1(i); g2(i); }}
console.log(seen.length, (n as any).h, (m as any).h);
{TAIL}"#
    ));
}

/// The receivers arrive one object at a time: each instance of the storing
/// method births the next receiver, under a composed key.
#[test]
fn receivers_that_arrive_one_by_one_share_the_store() {
    let mut src = String::from(
        r#"
class Builder {
  cache: any = new Map();
  data(node: any): any {
    let d = this.cache.get(node);
    if (d === undefined) { d = {}; this.cache.set(node, d); }
    return d;
  }
}
class Node {
  getType(b: any, output: any): any {
    const d = b.data(this);
    d.types = d.types || {};
    let type = d.types[output];
    if (type === undefined) { type = this.generate(b, output); d.types[output] = type; }
    return type;
  }
  generate(b: any, output: any): any { return "void"; }
}
function pre(i: number): string { const p = ["a0", "a1"]; return p[i % 2]; }
function suf(i: number): string { const s = ["b0", "b1"]; return s[i % 2]; }
"#,
    );
    for i in 0..8 {
        src += &format!(
            "class N{i} extends Node {{ generate(b: any, output: any): any {{ \
             const t = new N{}().getType(b, pre({i}) + suf({i})); return {}; }} }}\n",
            i + 1,
            if i % 2 == 0 { "t" } else { "this" }
        );
    }
    src += "class N8 extends Node {}\nconsole.log(typeof new N0().getType(new Builder(), pre(0) + suf(1)));\n";
    same_facts(&src);
}

/// Receivers stored into by hand, so that the order of arrival is the
/// test's.
struct Hand {
    m: crate::model::Model,
    objs: std::collections::HashMap<&'static str, u32>,
    region: u32,
}

impl Hand {
    fn new(sabotage: u8) -> Hand {
        let src = r#"
const all: any = { keys: 1,
  a: { r1: 1, f: 0 }, b: { r2: 1, f: 0 }, set: { r3: 1, set f(v: any) { throw v; } }, arr: [1],
  v1: { v1: 1 }, v2: { v2: 1 }, v3: { v3: 1 }, v4: { v4: 1 } };
try { all.set.f = 1; } catch (e) { console.log(e); }
console.log(all.keys, all.a.r1, all.b.r2, all.set.r3, all.arr[0], all.v1.v1, all.v2.v2, all.v3.v3, all.v4.v4);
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
        assert!(!m.aborted && m.sum.ready);
        m.store_relay_sabotage = sabotage;
        let first = m.atom("keys");
        let tm = (m.tmpls.iter())
            .position(|t| t.birth_keys.first() == Some(&first))
            .expect("the literal") as u32;
        let all = m.tmpl_toks(tm);
        let mut objs = std::collections::HashMap::new();
        for name in ["a", "b", "set", "arr", "v1", "v2", "v3", "v4"] {
            let f = m.atom(name);
            let held = (all.iter())
                .filter_map(|&t| m.fields.get(&(t, f)))
                .map(|&n| m.nodes[n as usize].pts.to_sorted())
                .find(|v| v.len() == 1)
                .expect("the field holds one object");
            objs.insert(name, held[0]);
        }
        let region = m.node_l("test-region");
        Hand { m, objs, region }
    }

    fn node(&mut self, objs: &[&str]) -> u32 {
        let n = self.m.node_l("test");
        self.give(n, objs);
        n
    }

    fn give(&mut self, n: u32, objs: &[&str]) {
        let toks: Vec<u32> = objs.iter().map(|o| self.objs[o]).collect();
        self.m.add(n, &toks, 0);
        self.m.solve();
    }

    /// A receiver that holds `objs` and stores `value` into field `f`.
    fn store(&mut self, objs: &[&str], value: &str, site: u32, region: u32) -> (u32, u32) {
        let (n, src) = (self.node(objs), self.node(&[value]));
        let key = crate::model::Key::Named(self.m.atom("f"));
        self.m.cons(
            n,
            crate::model::Cons::Store {
                key,
                src,
                site,
                region,
            },
        );
        self.m.solve();
        (n, src)
    }

    fn holds(&mut self, obj: &str, value: &str) -> bool {
        let f = self.m.atom("f");
        let n = self.m.field(self.objs[obj], f);
        self.m.nodes[n as usize].pts.contains_tok(self.objs[value])
    }
}

/// A receiver that lacks one of the relay's objects is no user of it: its
/// value does not reach that object.
#[test]
fn a_receiver_without_all_objects_does_not_join() {
    let run = |sabotage: u8| {
        let mut h = Hand::new(sabotage);
        let r = h.region;
        h.store(&["a", "b"], "v1", 0, r);
        h.store(&["a", "b"], "v2", 0, r);
        h.store(&["a"], "v3", 0, r);
        for (o, v) in [
            ("a", "v1"),
            ("b", "v1"),
            ("a", "v2"),
            ("b", "v2"),
            ("a", "v3"),
        ] {
            assert!(h.holds(o, v), "{o}.f lost {v} (sabotage {sabotage})");
        }
        (h.m.store_relay_made > 0, h.holds("b", "v3"))
    };
    assert_eq!(run(0), (true, false));
    assert_eq!(run(1), (false, false), "every store direct");
    assert_eq!(run(3), (true, true), "negative control: no join check");
}

/// A relay does not grow by an object one of its users lacks; it does once
/// every user holds it.
#[test]
fn a_relay_grows_by_what_every_user_holds() {
    let run = |sabotage: u8| {
        let mut h = Hand::new(sabotage);
        let r = h.region;
        h.store(&["a"], "v1", 0, r);
        let (n2, _) = h.store(&["a"], "v2", 0, r);
        let (n3, _) = h.store(&["a"], "v3", 0, r);
        h.give(n2, &["b"]);
        let early = h.holds("b", "v3");
        assert!(h.holds("b", "v2") && !h.holds("b", "v1"));
        h.give(n3, &["b"]);
        assert!(h.holds("b", "v3"));
        // The relay covers both now: a new user reaches both.
        h.store(&["a", "b"], "v4", 0, r);
        assert!(h.holds("a", "v4") && h.holds("b", "v4") && !h.holds("b", "v1"));
        (h.m.store_relay_made > 0, early)
    };
    assert_eq!(run(0), (true, false));
    assert_eq!(run(1), (false, false), "every store direct");
    assert_eq!(run(2), (true, true), "negative control: no growth check");
}

/// A summary copies the edges of a body's nodes into each run. A run whose
/// receiver holds `a` only is not stored into `b` when a receiver of the
/// body gets `b` later.
#[test]
fn no_relay_before_the_summaries() {
    let run = |sabotage: u8| {
        let mut h = Hand::new(sabotage);
        let r = h.region;
        h.m.sum.ready = false;
        h.store(&["a"], "v1", 0, r);
        let (n2, src) = h.store(&["a"], "v2", 0, r);
        // The run's copy of the source, with the copied edges.
        let run_src = h.node(&["v4"]);
        let succ: Vec<u32> = h.m.nodes[src as usize].succ.iter().copied().collect();
        for s in succ {
            h.m.edge(run_src, s);
        }
        h.m.sum.ready = true;
        h.give(n2, &["b"]);
        assert!(h.holds("a", "v4") && h.holds("b", "v2"));
        h.holds("b", "v4")
    };
    assert!(!run(0) && !run(1));
    assert!(run(4), "negative control: a relay made too early");
}

/// The site and the throw region are parts of the name: each region gets
/// what the store throws there, each site is a writer of the field.
#[test]
fn the_site_and_the_region_are_in_the_name() {
    let thrown = |sabotage: u8| {
        let mut h = Hand::new(sabotage);
        let (r1, r2) = (h.region, h.m.node_l("test-region-2"));
        h.store(&["set"], "v1", 0, r1);
        h.store(&["set"], "v2", 0, r1);
        h.store(&["set"], "v3", 0, r2);
        h.store(&["set"], "v4", 0, r2);
        let held = |n: u32| h.m.nodes[n as usize].pts.contains_tok(h.objs["v3"]);
        held(r2)
    };
    assert!(thrown(0) && thrown(1));
    assert!(
        !thrown(6),
        "negative control: the region is not in the name"
    );
    let writers = |sabotage: u8| {
        let mut h = Hand::new(sabotage);
        let r = h.region;
        for (v, site) in [("v1", 0), ("v2", 0), ("v3", 1), ("v4", 1)] {
            h.store(&["a"], v, site, r);
        }
        let f = h.m.atom("f");
        let crate::model::TokKind::Obj(tm, _) = h.m.toks[h.objs["a"] as usize] else {
            panic!("a is an object");
        };
        format!("{:?}", h.m.writers.get(&(tm, f)).expect("a writer"))
    };
    assert_eq!(writers(0), writers(1));
    assert_ne!(
        writers(7),
        writers(1),
        "negative control: the site is not in the name"
    );
}

/// An object that is no plain program object is stored into by every
/// receiver itself: an Array keeps the receiver node of each `length`
/// store (`Model::len_events`, read by the length rules).
#[test]
fn an_object_with_its_own_store_is_direct() {
    let events = |sabotage: u8| {
        let mut h = Hand::new(sabotage);
        h.m.held_lengths = true;
        h.m.len_events.clear();
        let (r, key) = (h.region, crate::model::Key::Named(h.m.atom("length")));
        let stores = ["v1", "v2", "v3"].map(|v| {
            let (n, src) = (h.node(&["a", "arr"]), h.node(&[v]));
            let c = crate::model::Cons::Store {
                key,
                src,
                site: 0,
                region: r,
            };
            h.m.cons(n, c);
            h.m.solve();
            (h.objs["arr"], n)
        });
        assert!(sabotage == 1 || h.m.store_relay_uses > 0);
        (stores.iter())
            .filter(|&&(t, n)| h.m.len_events.iter().any(|e| (e.0, e.3) == (t, n)))
            .count()
    };
    assert_eq!((events(0), events(1)), (3, 3));
    assert!(events(5) < 3, "negative control: any object on a relay");
}

/// Arrays, a function, a Proxy and a plain object in one set.
#[test]
fn special_objects_beside_a_plain_one() {
    same_facts(SPECIAL);
}

/// Objects on a relay become a prototype, escape to unknown code and get an
/// accessor of their own after the relay was used; more receivers and
/// values arrive after each step.
#[test]
fn objects_change_after_a_use() {
    same_facts(&format!(
        r#"{HEAD}
const seen: any[] = [];
const kid: any = Object.create(m);
s1.push(kid); s2.push(kid);
for (let i = 0; i < 8; i++) {{ a(i); b(i); c(i); d(i); }}
(globalThis as any).someHook?.(n, {{ inner: o1 }});
function e(i: number) {{ w(s1[i % s1.length], [i]); wk(s1[i % s1.length], "g", [i]); }}
for (let i = 0; i < 8; i++) {{ e(i); a(i); b(i); }}
Object.defineProperty(o2, "f", {{ set(v: any) {{ seen.push(v); }}, get() {{ return seen; }}, configurable: true }});
function h(i: number) {{ w(s2[i % s2.length], {{ h: i }}); wk(s2[i % s2.length], "g", {{ h: i }}); }}
for (let i = 0; i < 8; i++) {{ h(i); d(i); e(i); }}
console.log(kid.f, kid.g, seen.length, (o2 as any).f.length);
{TAIL}"#
    ));
}

const SPECIAL: &str = r#"
class P { 0: any = "init"; }
function w(o: any, i: number, v: any): void { o[i] = v; }
const arrs: any[] = [[1], new P()];
function u1(i: number) { w(arrs[i % 2], 0, i); }
function u2(i: number) { w(arrs[i % 2], 7, "s" + i); }
function u3(i: number) { w(arrs[i % 2], i, i > 1); }
for (let i = 0; i < 6; i++) { u1(i); u2(i); u3(i); }
const f: any = function () {}; f.k = 1;
const px: any = new Proxy({ k: 0 }, { set(t: any, p: any, v: any) { t[p] = [v]; return true; } });
const more: any[] = [f, px, new P(), arrs[0]];
function wk(o: any, v: any): void { o.k = v; }
function k1(i: number) { wk(more[i % 4], i); }
function k2(i: number) { wk(more[i % 4], "s"); }
function k3(i: number) { wk(more[i % 4], { i }); }
for (let i = 0; i < 6; i++) { k1(i); k2(i); k3(i); }
console.log(arrs[0].length, arrs[1][0], f.k, px.k, more[2].k, more[3].k);
"#;

/// A relay is no place of the program (`Model::relay_node`): on, off and
/// with the relay as an ordinary node (negative control), what `facts` reads.
fn three<T>(src: &str, read: impl Fn(&ProgramFacts) -> T) -> [T; 3] {
    ["", "storerelay", "storerelay-held"].map(|s| {
        let pf = facts_with(
            src,
            FactsConfig {
                sabotage: (!s.is_empty()).then(|| s.into()),
                value_records: true,
                ..Default::default()
            },
        );
        assert!(!pf.stats.aborted);
        assert_eq!(pf.stats.store_relays > 0, s != "storerelay", "{s}: {src}");
        read(&pf)
    })
}

/// `method_identity`: a method on its way into the property is not read.
#[test]
fn a_method_on_a_relay_is_not_read() {
    let mk = "function mk(i: number) { return { id: i, m(mark: number) { return mark + 1; } }; }\n";
    let called = "const xs = [mk(1), mk(2)];\nlet s = 0;\nfor (let i = 0; i < xs.length; i++) s += xs[i].m(1);\nconsole.log(s);\n";
    let read = "const a = mk(1), b = mk(2);\nconsole.log(a.m === b.m);\n";
    let unread = |src: &str| three(&format!("{mk}{src}"), |pf| pf.unread_methods.len());
    assert_eq!(unread(called), [1, 1, 0]);
    assert_eq!(unread(read), [0, 0, 0]);
}

/// Numbers that may be `-0`, stored through a relay into a field `read` uses.
fn signed(read: &str) -> String {
    format!(
        r#"
class M {{ f = 0; n = "m"; }}
class N {{ f = 0; n = "n"; }}
const ms: any[] = [new M(), new N()];
function w(o: any, v: number): void {{ o.f = v; }}
function a(i: number) {{ w(ms[i & 1], (i & 2 ? 1 : -1) * (i & 3)); }}
function b(i: number) {{ w(ms[i & 1], (i & 4 ? 1 : -1) * (i & 3)); }}
function c(i: number) {{ w(ms[i & 1], (i & 8 ? 1 : -1) * (i & 3)); }}
for (let i = 0; i < 16; i++) {{ a(i); b(i); c(i); }}
function r(i: number) {{ return {read}; }}
console.log(r(0), r(1));
"#
    )
}

/// `zero_sign`: the uses of a relay's value are those of the fields.
#[test]
fn a_relay_does_not_observe_a_negative_zero() {
    let tolerated = |pf: &ProgramFacts| pf.zero_sign_tolerated;
    let [on, off, held] = three(&signed("ms[i & 1].f | 0"), tolerated);
    assert_eq!(on, off);
    // Negative control: the uses of the relay are not known.
    assert!(held < on, "{held} {on}");
    // Observed for real: in every solve.
    let [seen, off, _] = three(&signed("1 / ms[i & 1].f"), tolerated);
    assert_eq!(seen, off);
    assert!(seen < on, "{seen} {on}");
}

/// `records`: a record on its way into the wrapper of a native argument.
#[test]
fn a_record_on_a_relay_keeps_its_verdict() {
    let src = "const u = { a: Math.random() > 2 ? 1 : 2, b: Math.random() > 2 };\nfunction show(x: unknown) { console.log({ u: x }); }\nshow(u);\nshow(5);\nshow(\"s\");\n";
    let [on, off, _] = three(src, |pf| {
        let t = (pf.templates.iter())
            .find(|t| t.birth_keys == ["a", "b"])
            .expect("the record");
        match &t.record {
            Ok(_) => "admitted".to_string(),
            Err(r) => r.why.to_string(),
        }
    });
    assert_eq!(on, off);
}

/// A relay widens nothing: a source that grows step by step after its first
/// use leaves an object that arrives later with the join of the sources.
#[test]
fn a_relay_does_not_widen_an_interval() {
    use crate::model::{Iv, prim, range::Rg};
    let run = |sabotage: u8| {
        let mut h = Hand::new(sabotage);
        h.m.exact_rules = true;
        let r = h.region;
        h.store(&["a"], "v1", 0, r);
        let (n2, src) = h.store(&["a"], "v2", 0, r);
        // The source itself holds what it gets.
        h.m.nodes[src as usize].set_relay(true);
        for i in 0..10 {
            h.m.cur_range = Some(Rg {
                num: Iv::int(0, i),
                chr: Iv::TOP,
                frac: false,
            });
            h.m.add(src, &[], prim::NUM);
            h.m.cur_range = None;
            h.m.solve();
        }
        h.give(n2, &["b"]);
        assert_eq!(h.m.store_relay_made > 0, sabotage != 1);
        let f = h.m.atom("f");
        let f = h.m.field(h.objs["b"], f);
        h.m.nodes[f as usize].range()
    };
    // `b.f` holds its first value 0 and the source's interval.
    assert_eq!(run(1), Iv::int(0, 9));
    assert_eq!(run(0), Iv::int(0, 9));
    assert_ne!(run(8), Iv::int(0, 9), "negative control: the relay widens");
}
