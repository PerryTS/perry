//! R-SHARED-RELAY (stores, `solve/store_relay.rs`): receivers that hold the
//! same set of objects and are stored into at one site under one key share
//! one application of the store; each further application is one edge.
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
    // A relay needs an application of two or more objects at once. The
    // suite's other worklist orders (`PERRY_FACTS_TEST_ORDER=lifo|shuffle`)
    // hand these small receivers their objects one at a time: there the
    // fixture compares the facts only.
    let one_at_a_time = std::env::var("PERRY_FACTS_TEST_ORDER")
        .is_ok_and(|o| o == "lifo" || o.starts_with("shuffle"));
    assert!(
        one_at_a_time || (pf.stats.store_relays > 0 && pf.stats.store_relay_uses > 0),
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

/// The receivers' set grows after a relay was used: the grown set is
/// another name, with a relay over all of its objects.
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
