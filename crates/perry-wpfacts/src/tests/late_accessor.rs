//! An accessor installed late in the solve (`Model::accessor_installed`)
//! answers the lookups the solve decided before it too. Rule R-VAR-MAP-KEYS
//! relies on it: a definition whose keys generation did not name installs
//! its accessors when the map arrives, after reads and calls of the key.
//!
//! Each program reads and calls `k` on a receiver, then an accessor whose
//! getter gives a `Got` reaches the object, its prototype or its class's
//! prototype through copies, a callback, a Map or an array. In every
//! worklist order the read and the call must give the `Got`.
//! `PERRY_FACTS_SABOTAGE=accreplay` drops the correction: an order that
//! then loses the `Got` had decided the lookup before the accessor came.
use super::*;
use crate::model::WlOrder;

const ORDERS: [WlOrder; 7] = [
    WlOrder::Fifo,
    WlOrder::Lifo,
    WlOrder::Shuffle(1),
    WlOrder::Shuffle(2),
    WlOrder::Shuffle(3),
    WlOrder::Shuffle(4),
    WlOrder::Shuffle(5),
];

/// `r` is the receiver, `h` the object that gets the accessor.
const RECEIVERS: &[(&str, &str)] = &[
    ("own", "var r: any = { x: 1 }; var h: any = r;"),
    (
        "prototype",
        "var h: any = { x: 1 }; var r: any = Object.create(h);",
    ),
    (
        "class",
        "class C { x = 1; } var r: any = new C(); var h: any = C.prototype;",
    ),
    (
        "method",
        "class C { k(): any { return null; } } var r: any = new C(); var h: any = C.prototype;",
    ),
];

/// The value on its way: `late(v, f)` runs `f` on `v`.
const WAYS: &[(&str, &str)] = &[
    (
        "copies",
        "function c1(x: any): any { return x; }
function c2(x: any): any { var y = c1(x); return y; }
function late(v: any, f: any): void { var a = c2(v); var b = a; f(b); }",
    ),
    (
        "callback",
        "function run(f: any, v: any): void { f(v); }
function late(v: any, f: any): void { run(function (w: any) { [w].forEach(function (u: any) { f(u); }); }, v); }",
    ),
    (
        "map",
        "var M: any = new Map(); var A: any[] = [];
function late(v: any, f: any): void { M.set('d', v); A.push(M.get('d')); f(A[0]); }",
    ),
];

const INSTALLS: &[(&str, &str)] = &[
    (
        "defineProperty",
        "late({ get: g, configurable: true }, function (d: any) { Object.defineProperty(h, 'k', d); });",
    ),
    (
        "defineProperties",
        "var m: any = { k: { configurable: true } };
var f: any; late(g, function (v: any) { f = v; });
m.k.get = f;
Object.defineProperties(h, m);",
    ),
    (
        "create",
        "var m: any = { k: { configurable: true } };
late(g, function (v: any) { m.k.get = v; });
late(Object.create({ q: 1 }, m), function (p: any) { Object.setPrototypeOf(r, p); });",
    ),
];

fn program(receiver: &str, way: &str, install: &str) -> String {
    format!(
        "class Got {{ w = 1; }}
{way}
{receiver}
function g(): any {{ return function () {{ return new Got(); }}; }}
function read(): any {{ return r.k; }}
function call(): any {{ return r.k(); }}
try {{ console.log(read(), call()); }} catch (e) {{ console.log('none'); }}
{install}
var v: any = read();
var a: any = v();
console.log(a.viaRead);
var b: any = call();
console.log(b.viaCall);
"
    )
}

/// Whether the read (the call) of `k` gives the accessor's `Got`.
fn gives(src: &str, order: WlOrder, sabotage: Option<&str>) -> [bool; 2] {
    let pf = facts_with(
        src,
        FactsConfig {
            sabotage: sabotage.map(|s| s.to_string()),
            wl_order: Some(order),
            ..FactsConfig::default()
        },
    );
    ["viaRead", "viaCall"].map(|key| {
        let sites: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
        assert!(!sites.is_empty(), "site {key} in\n{src}");
        sites
            .iter()
            .all(|s| s.top || objects_of(&s.receivers).iter().any(|r| r.ends_with(":Got")))
    })
}

#[test]
fn an_accessor_installed_late_answers_the_lookups_before_it() {
    let mut lost = std::collections::BTreeSet::new();
    for (rn, receiver) in RECEIVERS {
        for (wn, way) in WAYS {
            for (name, install) in INSTALLS {
                // `create` gives the receiver a prototype behind its own
                // class's: the class's method hides it.
                if *name == "create" && *rn != "own" {
                    continue;
                }
                let src = program(receiver, way, install);
                for order in ORDERS {
                    assert_eq!(
                        gives(&src, order, None),
                        [true, true],
                        "read, call: {rn}, {wn}, {name}, {order:?}\n{src}"
                    );
                    let [read, call] = gives(&src, order, Some("accreplay"));
                    for (what, ok) in [("read", read), ("call", call)] {
                        if !ok {
                            lost.insert((*rn, *name, what));
                        }
                    }
                }
            }
        }
    }
    // The lookups were decided first in some order, for every receiver and
    // way to install.
    for (rn, _) in RECEIVERS {
        for (name, _) in INSTALLS {
            for what in ["read", "call"] {
                assert!(
                    *name == "create" && *rn != "own" || lost.contains(&(*rn, *name, what)),
                    "no order decides the {what} first: {rn}, {name}; lost {lost:?}"
                );
            }
        }
    }
}
