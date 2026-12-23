//! `--allow-computed-proto-writes` (`FactsConfig::computed_proto_writes`):
//! the program runs every computed [[Set]] as Node does, so a store whose
//! key MAY be the String `"__proto__"` may run the `%Object.prototype%`
//! setter (ECMA-262 10.1.9.2 step 7, B.2.2.1.2 `O.[[SetPrototypeOf]](V)`):
//! each value it stores may become the receiver's prototype, and a later
//! read walks it (10.1.8.1). Without the flag the program checks the key and
//! stops before such a write (DECISIONS 217): nothing relinks. Every route
//! runs both ways.
use super::*;

fn facts(src: &str, allow: bool, sabotage: Option<&str>) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    let cfg = FactsConfig {
        computed_proto_writes: allow,
        sabotage: sabotage.map(str::to_string),
        ..FactsConfig::default()
    };
    crate::compute(&[(path, &hir)], &cfg)
}

/// What `r.keptv = j.tag` keeps.
fn kept(pf: &ProgramFacts) -> crate::derive::KindFact {
    let t = pf
        .templates
        .iter()
        .filter(|t| t.display.starts_with("t.ts"))
        .find(|t| t.fields.iter().any(|f| f.key == "keptv"))
        .unwrap_or_else(|| panic!("no keptv\n{}", pf.dump_text()));
    t.fields
        .iter()
        .find(|f| f.key == "keptv")
        .unwrap()
        .kind
        .clone()
}

/// `j.tag` is `fa` only through the chain: `a` (whose `tag` is `fa`) is
/// stored under the key `k1`, so `j.tag` finds the function when `a` became
/// j's prototype, and `a` itself (an object) when `k1` is `"tag"`.
fn program(recv: &str, key: &str, store: &str) -> String {
    format!(
        "function fa() {{ return 41; }}
         const a: any = {{ tag: fa }};
         const j: any = {recv};
         const k1: any = {key};
         {store}
         const r: any = {{ keptv: 0 }};
         r.keptv = j.tag;
         console.log(String(r.keptv));"
    )
}

fn reaches(recv: &str, key: &str, store: &str, allow: bool, sabotage: Option<&str>) -> bool {
    let k = kept(&facts(&program(recv, key, store), allow, sabotage));
    k.top || k.funcs >= 1
}

const UNKNOWN: &str = "process.argv[3]";

const RECEIVERS: [&str; 3] = [
    "{ own: 1 }",
    "JSON.parse(process.argv[2])",
    "new (class Q { own = 1; })()",
];

/// The [[Set]] routes of a computed key: PutValue (13.15.2), `Reflect.set`
/// (28.1.12), a logical assignment (13.15.2), a destructuring target
/// (13.15.5.6), a for-of target (14.7.5.6), and the two copy loops.
const SETS: [(&str, &str); 7] = [
    ("store", "j[k1] = a;"),
    ("Reflect.set", "Reflect.set(j, k1, a);"),
    ("logical assignment", "j[k1] &&= a;"),
    ("destructuring target", "[j[k1]] = [a];"),
    ("for-of target", "for (j[k1] of [a]) {}"),
    (
        "entries loop",
        "for (const [k, v] of [[k1, a]] as any[]) j[k] = v;",
    ),
    (
        "keys copy",
        "const s: any = {}; Object.defineProperty(s, k1, { value: a, enumerable: true });
         for (const k of Object.keys(s)) j[k] = s[k];",
    ),
];

#[test]
fn a_key_that_may_be_proto_relinks_with_the_flag() {
    for recv in RECEIVERS {
        for (what, store) in SETS {
            assert!(
                reaches(recv, UNKNOWN, store, true, None),
                "{what} into {recv}: the stored object may be the prototype"
            );
        }
    }
}

/// DECISIONS 217: the program stops before the write, so no route relinks.
#[test]
fn no_computed_key_relinks_without_the_flag() {
    for recv in RECEIVERS {
        for (what, store) in SETS {
            assert!(
                !reaches(recv, UNKNOWN, store, false, None),
                "{what} into {recv}: the checked store never names `__proto__`"
            );
        }
    }
}

/// Negative control (`PERRY_FACTS_SABOTAGE=protomay`): with the flag, only a
/// key whose known strings include `"__proto__"` relinks; the first test
/// must catch it.
#[test]
fn the_sabotage_loses_the_relink() {
    assert!(!reaches(
        RECEIVERS[0],
        UNKNOWN,
        SETS[0].1,
        true,
        Some("protomay")
    ));
}

/// A key that cannot be the String `"__proto__"` relinks nothing, flag or
/// not: a String with another prefix (7.1.19 ToPropertyKey keeps a String).
#[test]
fn a_key_that_cannot_spell_proto_relinks_nothing() {
    for key in ["\"p_\" + process.argv[3]"] {
        for allow in [true, false] {
            assert!(
                !reaches(RECEIVERS[0], key, SETS[0].1, allow, None),
                "{key} (flag {allow})"
            );
        }
    }
}

/// A String that may complete to `"__proto__"` is one that may be it.
#[test]
fn a_prefix_that_may_spell_proto_relinks_with_the_flag() {
    let key = "\"__pro\" + process.argv[3]";
    assert!(reaches(RECEIVERS[0], key, SETS[0].1, true, None));
    assert!(!reaches(RECEIVERS[0], key, SETS[0].1, false, None));
}

/// A definition is no [[Set]] (CreateDataProperty, 7.3.5; 10.1.6.3): a
/// computed literal key or `Object.defineProperty` makes an own property
/// named `"__proto__"` and relinks nothing, flag or not.
#[test]
fn a_definition_under_an_unknown_key_relinks_nothing() {
    for allow in [true, false] {
        let lit = "function fa() { return 41; }
             const a: any = { tag: fa };
             const k1: any = process.argv[3];
             const j: any = { [k1]: a };
             const r: any = { keptv: 0 };
             r.keptv = j.tag;
             console.log(String(r.keptv));";
        let k = kept(&facts(lit, allow, None));
        assert!(!k.top && k.funcs == 0, "literal key (flag {allow}): {k:?}");
        let def = "Object.defineProperty(j, k1, { value: a, enumerable: true });";
        assert!(
            !reaches(RECEIVERS[0], UNKNOWN, def, allow, None),
            "defineProperty (flag {allow})"
        );
    }
}
