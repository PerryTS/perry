//! Rule R-TALEN-CHAIN: a `length` read of a typed array is the
//! `%TypedArray%.prototype` getter's Number only while the typed array has
//! the chain it was born with (ECMA-262 10.1.8.1 OrdinaryGet steps 2-3,
//! 23.2.3.21, 10.1.14). On another chain (`a.__proto__ = v`,
//! `Reflect.construct(TA, args, G)`) the read is the ordinary [[Get]]:
//! the given chain's `length`, `undefined` at a chain end without one,
//! whenever in the solve the other chain arrives.
//! `PERRY_FACTS_SABOTAGE=talenchain`: the read keeps the getter's claim.
use super::*;
use crate::model::WlOrder;
use perry_hir::ValueKinds as K;

const ORDERS: [Option<WlOrder>; 5] = [
    None,
    Some(WlOrder::Fifo),
    Some(WlOrder::Lifo),
    Some(WlOrder::Shuffle(1)),
    Some(WlOrder::Shuffle(2)),
];

/// The kinds claimed at the reads named `key` of `src`.
fn kinds_in(src: &str, key: &str, sabotage: Option<&str>, order: Option<WlOrder>) -> u16 {
    let cfg = FactsConfig {
        verify_facts: true,
        sabotage: sabotage.map(str::to_owned),
        max_work: Some(50_000_000),
        wl_order: order,
        ..Default::default()
    };
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(!pf.stats.aborted);
    let at: Vec<u16> = pf
        .bindings
        .iter()
        .flat_map(|b| &b.value_kinds)
        .filter(|(_, k, _)| k == key)
        .map(|(_, _, kinds)| *kinds)
        .collect();
    at.iter().copied().reduce(|a, b| a | b).unwrap_or(K::ALL)
}

/// In every worklist order.
fn kinds(src: &str) -> u16 {
    let all: Vec<u16> = ORDERS
        .iter()
        .map(|&o| kinds_in(src, "length", None, o))
        .collect();
    assert!(all.iter().all(|&k| k == all[0]), "{src}: {all:x?}");
    all[0]
}

const READ: &str = "function len(x: any) { const n = x.length; return n; }\nconsole.log(len(a));\n";

#[test]
fn control_the_birth_chain_reads_the_number() {
    for birth in ["new Uint16Array(3)", "new Int8Array([1, 2])"] {
        let src = format!("const a: any = {birth};\n{READ}");
        assert_eq!(kinds(&src), K::NUMBER, "{birth}");
    }
}

#[test]
fn another_prototype_before_the_read() {
    for (birth, relink) in [
        ("new Uint16Array(3)", "a.__proto__ = {};"),
        ("new Uint16Array(3)", "a[\"__proto__\"] = {};"),
        ("new Uint8Array(3)", "a.__proto__ = null;"),
        ("new Uint8Array(3)", "Object.setPrototypeOf(a, {});"),
        ("new Uint8Array(3)", "if (Date.now() > 0) a.__proto__ = {};"),
        ("Reflect.construct(Int8Array, [2], class G {})", ""),
        ("Reflect.construct(Int8Array, [2], function G() {})", ""),
    ] {
        let src = format!("const a: any = {birth};\n{relink}\n{READ}");
        let k = kinds(&src);
        assert_ne!(k & K::UNDEFINED, 0, "{birth} {relink}: {k:#x}");
    }
}

/// The other chain arrives after the read was answered: in a later
/// statement, and in a function the solve reaches late.
#[test]
fn another_prototype_after_the_read() {
    for src in [
        format!("const a: any = new Uint16Array(3);\n{READ}a.__proto__ = {{}};\n"),
        format!("const a: any = new Uint16Array(3);\n{READ}a.__proto__ = null;\n"),
        format!(
            "function id(x: any): any {{ return x; }}\n\
             function cut(x: any) {{ id(id(id(x))).__proto__ = id(id({{}})); }}\n\
             const a: any = new Uint16Array(3);\n{READ}cut(a);\n"
        ),
        format!(
            "const a: any = new Uint8Array(3);\n{READ}\
             const cuts = [(x: any) => {{ x.__proto__ = {{}}; }}];\nfor (const f of cuts) f(a);\n"
        ),
        format!(
            "function id(x: any): any {{ return x; }}\nclass G {{}}\n\
             const a: any = Reflect.construct(id(id(Int8Array)), [2], id(id(id(G))));\n{READ}"
        ),
    ] {
        let k = kinds(&src);
        assert_ne!(k & K::UNDEFINED, 0, "{src}: {k:#x}");
    }
}

/// The length was already used as a loop bound and for an index when the
/// other chain arrives: `a[i]` and `a.length` in one loop.
#[test]
fn a_loop_bound_and_an_index_after_the_relink() {
    for src in [
        "const a: any = new Uint16Array(3);\na.__proto__ = {};\nlet s = 0;\n\
         for (let i = 0; i < a.length; i++) s += a[i];\nconsole.log(s, a[a.length - 1]);\n",
        "function sum(x: any) { let t = 0; for (let i = 0; i < x.length; i++) t += x[i]; return t; }\n\
         const a: any = new Uint16Array(3);\nconsole.log(sum(a));\na.__proto__ = {};\nconsole.log(sum(a));\n",
        "function sum(x: any) { let t = 0; for (let i = 0; i < x.length; i++) t += x[i]; return t; }\n\
         class G {}\nconst a: any = Reflect.construct(Uint8Array, [4], G);\nconsole.log(sum(a), a[a.length - 1]);\n",
    ] {
        let k = kinds(src);
        assert_ne!(k & K::UNDEFINED, 0, "{src}: {k:#x}");
    }
}

/// The given chain holds a `length`: the read is what it holds.
#[test]
fn the_given_chain_holds_a_length() {
    let src = format!(
        "const a: any = new Uint16Array(3);\na.__proto__ = {{ length: \"nine\" }};\n{READ}"
    );
    let k = kinds(&src);
    assert_ne!(k & K::STRING, 0, "{k:#x}");
    let src = format!(
        "class G {{}}\n(G.prototype as any).length = \"nine\";\n\
         const a: any = Reflect.construct(Int8Array, [2], G);\n{READ}"
    );
    let k = kinds(&src);
    assert_ne!(k & K::STRING, 0, "{k:#x}");
}

#[test]
fn another_typed_arrays_prototype_changes_nothing() {
    let src = format!(
        "const a: any = new Uint16Array(3);\nconst b: any = new Uint16Array(2);\n\
         b.__proto__ = {{}};\nconsole.log(b);\n{READ}"
    );
    assert_eq!(kinds(&src), K::NUMBER);
}

/// The control: without the rule a read answered before the other chain
/// arrives keeps the getter's claim.
#[test]
fn sabotage_claims_no_undefined() {
    let src = format!("class G {{}}\nconst a: any = Reflect.construct(Int8Array, [2], G);\n{READ}");
    for o in ORDERS {
        let k = kinds_in(&src, "length", Some("talenchain"), o);
        assert_eq!(k & K::UNDEFINED, 0, "{o:?}: {k:#x}");
    }
}
