//! R-DESCS-KEYED: `Object.getOwnPropertyDescriptors(o)` (ECMA-262 20.1.2.9)
//! holds, under each own key of o, the descriptor of that key alone. For an
//! object whose own names are known the solve keeps that map key by key, a
//! for-in over it runs per key, and `Object.defineProperty(t, key, ds[key])`
//! installs each accessor under its own name. Any other object, and a map or
//! a chain whose keys are not known, keeps the one merged descriptor.
//! `PERRY_FACTS_SABOTAGE=desckey`: off.
use super::*;
use crate::model::WlOrder;

/// P's getters `a` and `b` give an `AA` and a `BB`. `pre`: code before the
/// map `ds` of `of` is made; `mid`: between the map and the loop.
fn copy(pre: &str, of: &str, mid: &str, post: &str) -> String {
    format!(
        r#"class AA {{ ax = 1; }}
class BB {{ bx = 2; }}
class P {{ get a() {{ return new AA(); }} get b() {{ return new BB(); }} m() {{ return 1; }} }}
class T {{ own = 1; }}
{pre}
const ds: any = Object.getOwnPropertyDescriptors({of});
{mid}
for (const key in ds) {{ if (ds[key].get !== undefined) Object.defineProperty(T.prototype, key, ds[key]); }}
const t: any = new T();
console.log(t.a.ax, t.b.bx, t.own);
{post}
"#
    )
}

fn receivers(pf: &ProgramFacts, key: &str) -> Vec<String> {
    let mut v: Vec<String> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && !s.is_call)
        .flat_map(|s| {
            let mut r = objects_of(&s.receivers);
            if s.top {
                r.push("TOP".into());
            }
            r
        })
        .map(|r| r.rsplit(':').next().unwrap_or(&r).to_string())
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Does `t.a` read P's getter `a` alone, and `t.b` P's `b`?
fn keyed(pf: &ProgramFacts) -> bool {
    receivers(pf, "ax") == ["AA"] && receivers(pf, "bx") == ["BB"]
}

fn off(src: &str) -> ProgramFacts {
    facts_with(
        src,
        FactsConfig {
            sabotage: Some("desckey".into()),
            ..Default::default()
        },
    )
}

#[test]
fn each_accessor_is_defined_under_its_own_name() {
    let src = copy("", "P.prototype", "", "");
    let pf = facts(&src);
    assert!(keyed(&pf), "{}", pf.dump_text());
    assert!(!keyed(&off(&src)), "the control merges the descriptors");
}

#[test]
fn a_symbol_key_stays_out_of_the_loop_and_in_the_map() {
    let pf = facts(&copy(
        "class S { sx = 3; } class Q extends P { get a() { return new AA(); } get b() { return new BB(); } get [Symbol.toStringTag](): any { return new S(); } }",
        "Q.prototype",
        "",
        "const y = ds[Symbol.toStringTag].get.call(null); console.log(y.sx);",
    ));
    assert!(keyed(&pf), "{}", pf.dump_text());
    assert_eq!(receivers(&pf, "sx"), ["S"], "{}", pf.dump_text());
}

#[test]
fn a_key_the_program_adds_to_the_map_joins() {
    let pf = facts(&copy(
        "class CC { cx = 3; }",
        "P.prototype",
        "ds.c = { get() { return new CC(); } };",
        "console.log(t.c.cx);",
    ));
    assert!(keyed(&pf), "{}", pf.dump_text());
    assert_eq!(receivers(&pf, "cx"), ["CC"], "{}", pf.dump_text());
}

#[test]
fn an_unknown_key_written_to_the_map_runs_every_key() {
    let pf = facts(&copy(
        "class CC { cx = 3; }",
        "P.prototype",
        "ds[String(Math.random())] = { get() { return new CC(); } };",
        "",
    ));
    let a = receivers(&pf, "ax");
    assert!(
        a.iter().any(|r| r == "CC" || r == "TOP"),
        "{a:?}\n{}",
        pf.dump_text()
    );
}

#[test]
fn an_enumerable_key_of_object_prototype_runs_every_key() {
    let pf = facts(&copy(
        "class CC { cx = 3; } (Object.prototype as any).late = { get() { return new CC(); } };",
        "P.prototype",
        "",
        "console.log(t.late.cx);",
    ));
    let c = receivers(&pf, "cx");
    assert!(
        c.iter().any(|r| r == "CC" || r == "TOP"),
        "{c:?}\n{}",
        pf.dump_text()
    );
}

#[test]
fn a_name_added_to_the_source_joins() {
    let pf = facts(&copy(
        "class CC { cx = 3; } Object.defineProperty(P.prototype, \"c\", { get() { return new CC(); }, configurable: true });",
        "P.prototype",
        "",
        "console.log(t.c.cx);",
    ));
    assert!(keyed(&pf), "{}", pf.dump_text());
    assert_eq!(receivers(&pf, "cx"), ["CC"], "{}", pf.dump_text());
}

#[test]
fn a_source_written_under_an_unknown_key_keeps_the_merged_descriptor() {
    let pf = facts(&copy(
        "class CC { cx = 3; } (P.prototype as any)[String(Math.random())] = new CC();",
        "P.prototype",
        "",
        "",
    ));
    assert!(!keyed(&pf), "{}", pf.dump_text());
}

/// Two objects at one call: each has its own map, so `b` of the first is
/// `undefined` and never the second's.
#[test]
fn several_objects_do_not_cross_their_keys() {
    let pf = facts(
        r#"class AA { ax = 1; }
class BB { bx = 2; }
class P { get a() { return new AA(); } get k() { return new AA(); } }
class Q { get b() { return new BB(); } get k() { return new BB(); } }
function descs(o: any): any { return Object.getOwnPropertyDescriptors(o); }
const dp: any = descs(P.prototype);
const dq: any = descs(Q.prototype);
const x = dp.k.get.call(null);
const y = dq.k.get.call(null);
console.log(x.ax, y.bx);
"#,
    );
    assert_eq!(receivers(&pf, "ax"), ["AA"], "{}", pf.dump_text());
    assert_eq!(receivers(&pf, "bx"), ["BB"], "{}", pf.dump_text());
}

/// The accessor `c` is named in a function only an unfolding call chain
/// reaches, after reads and stores of `c` on the target, its subclass and an
/// object with a field `c` of its own were generated.
fn late_name() -> String {
    r#"class CC { cx = 3; }
class P { get a(): any { return 1; } }
class T { own = 1; constructor(v: any) { (this as any).c = v; } rd(): any { return (this as any).c; } }
class S extends T { sub = 2; rds(): any { return (this as any).c; } }
class F extends T { c: any = 30; rdf(): any { return this.c; } }
const t: any = new T(4), s: any = new S(5), f: any = new F(6);
console.log(t.rd(), s.rds(), f.rdf());
s.c = 7; f.c = 8;
function l3() { Object.defineProperty(P.prototype, "c", { get() { return new CC(); }, set(v: any) {}, configurable: true }); }
function l2() { return l3; }
function l1() { return l2; }
l1()()();
const ds: any = Object.getOwnPropertyDescriptors(P.prototype);
for (const key in ds) { if (ds[key].get !== undefined) Object.defineProperty(T.prototype, key, ds[key]); }
const u: any = new S(9);
console.log(u.rd().cx, u.rds().cx, u.c.cx);
"#
    .into()
}

#[test]
fn a_name_found_late_reaches_the_reads_made_before_it() {
    // `rd` and `rds` also run on the objects made before the loop, which
    // hold a number under `c`: the getter's `CC` must join those reads.
    let pf = facts(&late_name());
    assert!(
        receivers(&pf, "cx").iter().any(|r| r == "CC"),
        "{}",
        pf.dump_text()
    );
}

/// `Object.defineProperties(t, getOwnPropertyDescriptors(P.prototype))`:
/// no loop, the same keys.
#[test]
fn a_map_given_to_define_properties_keeps_each_accessor() {
    let pf = facts(
        r#"class AA { ax = 1; }
class BB { bx = 2; }
class P { get a() { return new AA(); } get b() { return new BB(); } }
class T { own = 1; }
Object.defineProperties(T.prototype, Object.getOwnPropertyDescriptors(P.prototype));
const t: any = new T();
console.log(t.a.ax, t.b.bx);
"#,
    );
    assert!(
        receivers(&pf, "ax").iter().any(|r| r == "AA" || r == "TOP"),
        "{}",
        pf.dump_text()
    );
    assert!(
        receivers(&pf, "bx").iter().any(|r| r == "BB" || r == "TOP"),
        "{}",
        pf.dump_text()
    );
}

/// The sources of the cases above, in two more orders: the same facts.
#[test]
fn the_maps_do_not_depend_on_the_order() {
    let late = "class CC { cx = 3; } Object.defineProperty(P.prototype, \"c\", { get() { return new CC(); }, configurable: true });";
    let srcs = [
        copy("", "P.prototype", "", ""),
        copy("", "P.prototype", "ds.c = { get() { return 1; } };", ""),
        copy(
            "",
            "P.prototype",
            "ds[String(Math.random())] = { get() { return 1; } };",
            "",
        ),
        copy("", "P.prototype", "", late),
        copy(
            "",
            "P.prototype",
            "",
            "(P.prototype as any)[String(Math.random())] = 1;",
        ),
        copy("(Object.prototype as any).late = 1;", "P.prototype", "", ""),
        copy(
            "class Q { get a() { return 1; } get q() { return 2; } }",
            "Math.random() > 0.5 ? P.prototype : Q.prototype",
            "",
            "",
        ),
        copy("", "Math.random() > 0.5 ? P.prototype : { lit: 1 }", "", ""),
        copy("", "new Proxy(P.prototype, {})", "", ""),
        late_name(),
    ];
    for src in &srcs {
        let dump = |order| {
            let cfg = FactsConfig {
                wl_order: Some(order),
                ..Default::default()
            };
            super::order_independence::order_free(&facts_with(src, cfg).dump_text())
        };
        let first = dump(WlOrder::Fifo);
        for order in [WlOrder::Lifo, WlOrder::Shuffle(1), WlOrder::Shuffle(2)] {
            assert_eq!(first, dump(order), "{order:?}\n{src}");
        }
    }
}
