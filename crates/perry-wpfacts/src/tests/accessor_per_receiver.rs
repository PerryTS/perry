//! Rule R-ACC-RECV: a read that finds a getter is `Call(getter, Receiver)`
//! (ECMA-262 10.1.8.1 step 7), a store that finds a setter is
//! `Call(setter, Receiver, « V »)` (10.1.9.2 step 7). Each receiver layout
//! of an accessor group has its own call: the accessor's run for that
//! layout reads and writes that layout's receivers, and its result reaches
//! the reads on them, none other. Every test checks the value set of each
//! read (or stored field) by receiver, so a result routed to another
//! receiver's read fails it. `PERRY_FACTS_SABOTAGE=accrecv` hands every
//! read the result of the group's first layout.
use super::*;

fn kind<'a>(pf: &'a ProgramFacts, class: &str, key: &str) -> &'a crate::derive::KindFact {
    &field(tmpl(pf, class), key).kind
}

fn holds(k: &crate::derive::KindFact, class: &str) -> bool {
    k.objs.iter().any(|d| d.ends_with(&format!(":{class}")))
}

/// `K1.f` holds no object and `K2.f` holds a `P`.
fn split(pf: &ProgramFacts) {
    let (k1, k2) = (kind(pf, "K1", "f"), kind(pf, "K2", "f"));
    assert!(
        !k1.top && k1.objs.is_empty() && !k2.top && holds(k2, "P"),
        "K1.f {k1:?}\nK2.f {k2:?}\n{}",
        pf.dump_text()
    );
}

const SINKS: &str = "class P { lm = 7; }
class K1 { f: any = 0; }
class K2 { f: any = 0; }
const k1 = new K1(), k2 = new K2();
";

const TWO_OBJECTS: &str = "const sink: any[] = [];
class A { v: any; constructor(v: any) { this.v = v; } get me(): any { sink.push(this); return this.v; } }
const a1 = new A(1), a2 = new A(new P());
k1.f = a1.me;
k2.f = a2.me;
console.log(typeof k1.f, k2.f.lm, sink.length);";

// Node: prints `number 7 2`.
#[test]
fn a_getter_returns_what_its_own_receiver_holds() {
    split(&facts(&format!("{SINKS}{TWO_OBJECTS}")));
}

// Node: prints `7 string`.
#[test]
fn reflect_get_runs_the_getter_on_the_given_receiver() {
    split(&facts(&format!(
        "{SINKS}class B {{ tag: any = 'B'; get who(): any {{ return this.tag; }} }}
         const other = {{ tag: new P() }};
         k2.f = Reflect.get(new B(), 'who', other);
         k1.f = new B().who;
         console.log(k2.f.lm, typeof k1.f);"
    )));
}

const SHARED_PROTO: &str = "class Base {}
class C1 extends Base { g: any = 1; }
class C2 extends Base { g: any = new P(); }
Object.defineProperty(Base.prototype, 'gg', { get(this: any) { return this.g; }, configurable: true });
const c1: any = new C1(), c2: any = new C2();
k1.f = c1.gg;
k2.f = c2.gg;
console.log(typeof k1.f, k2.f.lm);";

// Node: prints `number 7`.
#[test]
fn a_getter_on_a_shared_prototype_reads_each_class_apart() {
    split(&facts(&format!("{SINKS}{SHARED_PROTO}")));
}

// Node: prints `true true 1 2`.
#[test]
fn a_caching_getter_keeps_one_cache_per_receiver() {
    let pf = facts(&format!(
        "{SINKS}class Base {{ _c: any; }}
         class S1 extends Base {{ id = 1; }}
         class S2 extends Base {{ id = 2; }}
         for (const p of ['x', 'y']) Object.defineProperty(Base.prototype, p, {{ get(this: any) {{
           this._c = this._c || {{}};
           let s = this._c[p];
           if (s === undefined) {{ s = {{ of: this, p }}; this._c[p] = s; }}
           return s;
         }} }});
         const s1: any = new S1(), s2: any = new S2();
         (k1 as any).f = s1.x.of;
         (k2 as any).f = s2.y.of;
         console.log(k1.f === s1, k2.f === s2, k1.f.id, k2.f.id);"
    ));
    let (k1, k2) = (kind(&pf, "K1", "f"), kind(&pf, "K2", "f"));
    assert!(
        holds(k1, "S1") && !holds(k1, "S2") && holds(k2, "S2") && !holds(k2, "S1"),
        "K1.f {k1:?}\nK2.f {k2:?}\n{}",
        pf.dump_text()
    );
}

/// The negative control: with every read handed the first layout's
/// result, the read on the second receiver loses its `P`.
#[test]
fn sabotage_hands_a_read_another_receivers_result() {
    let cfg = FactsConfig {
        sabotage: Some("accrecv".into()),
        ..Default::default()
    };
    let pf = facts_with(&format!("{SINKS}{SHARED_PROTO}"), cfg);
    let k2 = kind(&pf, "K2", "f");
    assert!(!holds(k2, "P"), "K2.f {k2:?}\n{}", pf.dump_text());
}

fn stored(pf: &ProgramFacts) {
    let (d1, d2) = (kind(pf, "D1", "x_"), kind(pf, "D2", "x_"));
    assert!(
        !d1.top && holds(d1, "P") && !d2.top && d2.objs.is_empty(),
        "D1.x_ {d1:?}\nD2.x_ {d2:?}\n{}",
        pf.dump_text()
    );
}

// Node: prints `7 string`.
#[test]
fn a_setter_stores_into_its_own_receiver() {
    stored(&facts(
        "class P { lm = 7; }
         class Base { set x(v: any) { (this as any).x_ = v; } }
         class D1 extends Base { x_: any = 0; }
         class D2 extends Base { x_: any = 0; }
         const d1 = new D1(), d2 = new D2();
         d1.x = new P();
         d2.x = 's';
         console.log(d1.x_.lm, typeof d2.x_);",
    ));
}

// Node: prints `7 string`.
#[test]
fn reflect_set_runs_the_setter_on_the_given_receiver() {
    stored(&facts(
        "class P { lm = 7; }
         class Base { set x(v: any) { (this as any).x_ = v; } }
         class D1 extends Base { x_: any = 0; }
         class D2 extends Base { x_: any = 0; }
         const d1 = new D1(), d2 = new D2();
         Reflect.set(Base.prototype, 'x', new P(), d1);
         Reflect.set(d1, 'x', 's', d2);
         console.log(d1.x_.lm, typeof d2.x_);",
    ));
}

// Node: prints `7 string u,v`.
#[test]
fn computed_key_accessor_pairs_run_on_each_receiver() {
    let pf = facts(
        "class P { lm = 7; }
         class T { }
         class T1 extends T { m_: any = 0; }
         class T2 extends T { m_: any = 0; }
         class K1 { f: any = 0; }
         class K2 { f: any = 0; }
         const k1 = new K1(), k2 = new K2();
         const names = ['u', 'v'];
         for (const nm of names) Object.defineProperty(T.prototype, nm, {
           get(this: any) { return this.m_; },
           set(this: any, x: any) { this.m_ = x; },
         });
         const t1: any = new T1(), t2: any = new T2();
         for (const nm of names) { t1[nm] = new P(); t2[nm] = 's'; }
         for (const nm of names) { k1.f = t1[nm]; k2.f = t2[nm]; }
         console.log(k1.f.lm, typeof k2.f, names.join());",
    );
    let (m1, m2) = (kind(&pf, "T1", "m_"), kind(&pf, "T2", "m_"));
    let (k1, k2) = (kind(&pf, "K1", "f"), kind(&pf, "K2", "f"));
    assert!(
        holds(m1, "P") && m2.objs.is_empty() && holds(k1, "P") && k2.objs.is_empty(),
        "T1.m_ {m1:?}\nT2.m_ {m2:?}\nK1.f {k1:?}\nK2.f {k2:?}\n{}",
        pf.dump_text()
    );
}
