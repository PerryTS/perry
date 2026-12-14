//! FBSPREAD1: rule U8's pair bookkeeping (`Model::assign_into`, `Model::own_computed`) is a set per
//! object: every (target, site) copy meets every computed own key of its source once, in either
//! arrival order, however many copies a source has.
use super::*;

fn verdicts(src: &str, key: &str, sabotage: Option<&str>) -> Vec<String> {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        // DECISIONS 217: the Node treatment of a computed or copied
        // `__proto__` key (`--allow-computed-proto-writes`); the default is
        // `tests::computed_proto_writes`.
        computed_proto_writes: true,
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[(path, &hir)], &cfg);
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && !s.is_call)
        .collect();
    s.sort_by_key(|s| (s.module, s.byte_offset));
    s.iter().map(|s| format!("{:?}", s.verdict)).collect()
}

fn mono(v: &[String]) -> usize {
    v.iter()
        .filter(|x| *x == "T0Mono" || x.starts_with("T0Mono("))
        .count()
}

/// One source with a computed key that may be `__proto__` (a constant key is a named own key now, which
/// the named copy relinks without the pair bookkeeping) copied into three classes at three sites: each
/// copy is Set(B_i, "__proto__", C) (20.1.2.1 step 4.b.iii.2.b, B.2.2.1.2), so each subclass
/// constructs through C and `b.x` is undefined: no site of `x` is proven to the A field.
const THREE: &str = "class A { x: any = { zz: 1 }; }\nclass C {}\nclass B1 extends A {}\nclass B2 extends A {}\nclass B3 extends A {}\nclass D1 extends B1 {}\nclass D2 extends B2 {}\nclass D3 extends B3 {}\nconst k: any = process.argv[2] ?? \"__proto__\";\nconst src: any = { [k]: C };\nObject.assign(B1, src);\nObject.assign(B2, src);\nObject.assign(B3, src);\nconst go = () => { const a: any = new D1(); a.x; const b: any = new D2(); b.x; const c: any = new D3(); c.x; };\ngo();\n";

#[test]
fn assign_pairs_every_copy_relinks() {
    let v = verdicts(THREE, "x", None);
    assert_eq!(v.len(), 3, "{v:?}");
    assert_eq!(
        mono(&v),
        0,
        "every Object.assign target is relinked to C: {v:?}"
    );
}

/// Negative control: with the copies' replay of the source's keys off, the relinks are missed
/// and the reads look proven (the test above must catch it).
#[test]
fn assign_pairs_sabotage_is_caught() {
    let v = verdicts(THREE, "x", Some("assignpairs"));
    assert!(mono(&v) > 0, "sabotage must lose the relinks: {v:?}");
}

/// The same copy repeated (one target, one site, reached by many calls) relinks once and keeps
/// the other classes untouched: B2 is never a target, so its subclass still reads A's field.
#[test]
fn assign_pairs_repeat_copy_keeps_others() {
    let src = "class A { x: any = { zz: 1 }; }\nclass C {}\nclass B1 extends A {}\nclass B2 extends A {}\nclass D1 extends B1 {}\nclass D2 extends B2 {}\nconst k: any = process.argv[2] ?? \"__proto__\";\nconst src: any = { [k]: C };\nconst cp = (t: any) => Object.assign(t, src);\ncp(B1); cp(B1); cp(B1);\nconst go = () => { const a: any = new D1(); a.x; const b: any = new D2(); b.x; };\ngo();\n";
    let v = verdicts(src, "x", None);
    assert_eq!(v.len(), 2, "{v:?}");
    assert_eq!(mono(&v[..1]), 0, "D1 constructs through C: {v:?}");
    assert_eq!(mono(&v[1..]), 1, "D2 keeps A: {v:?}");
}
