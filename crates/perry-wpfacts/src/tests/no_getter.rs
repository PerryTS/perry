//! An accessor property whose [[Get]] is undefined reads `undefined`
//! (ECMA-262 10.1.8.1 OrdinaryGet step 6; `Cons::NoGetter`): what an array
//! method, a copy or a list of own values hands out of it may be
//! `undefined`, never only the other elements' numbers.
//! `PERRY_FACTS_SABOTAGE=nogetter`: off.
use super::*;

/// Whether parameter 0 of `cb` is a proven number.
fn number(src: &str, sabotage: Option<&str>) -> bool {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == "cb")
        .expect("function cb")
        .params[0]
        .id;
    let cfg = FactsConfig {
        sabotage: sabotage.map(Into::into),
        ..Default::default()
    };
    let pf = facts_with(src, cfg);
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    let (_, b) = mb.locals.iter().find(|(l, _)| *l == id).expect("local");
    b.prims == crate::model::prim::NUM && !b.top && !b.other
}

fn program(object: &str, define: &str, run: &str) -> String {
    format!(
        "let sum = 0; function cb(x: any) {{ sum += x; return x; }}
         const o: any = {object}; {define}
         {run} console.log(sum);"
    )
}

/// Definitions of an accessor without a getter under `K`.
const MISSING: [&str; 6] = [
    "Object.defineProperty(o, 'K', { enumerable: true, set(v: any) {} });",
    "Object.defineProperty(o, 'K', { enumerable: true, get: undefined });",
    "Object.defineProperty(o, 'K', { enumerable: true, set: undefined });",
    "Object.defineProperties(o, { 'K': { enumerable: true, set(v: any) {} } });",
    "Reflect.defineProperty(o, 'K', { enumerable: true, set(v: any) {} });",
    "o.__defineSetter__('K', function (v: any) {});",
];

/// The same with a getter that returns a number.
const PRESENT: [&str; 3] = [
    "Object.defineProperty(o, 'K', { enumerable: true, get() { return 7; } });",
    "Object.defineProperty(o, 'K', { enumerable: true, get() { return 7; }, set(v: any) {} });",
    "Object.defineProperties(o, { 'K': { enumerable: true, get() { return 7; } } });",
];

const OWN_VALUES: [&str; 5] = [
    "Object.values(o).forEach(cb);",
    "Object.values({ ...o }).forEach(cb);",
    "Object.values(Object.assign({}, o)).forEach(cb);",
    "const { a, ...q } = o; Object.values(q).forEach(cb);",
    "for (const q in o) cb(o[q]);",
];

#[test]
fn an_index_without_a_getter_is_an_undefined_element() {
    for d in MISSING {
        for m in ["forEach", "map", "some", "every", "flatMap"] {
            let src = program("[1, 2, 3]", &d.replace('K', "1"), &format!("o.{m}(cb);"));
            assert!(!number(&src, None), "{src}");
        }
    }
}

#[test]
fn an_own_key_without_a_getter_is_an_undefined_value() {
    for d in MISSING {
        for run in OWN_VALUES {
            let src = program("{ a: 1 }", &d.replace('K', "x"), run);
            assert!(!number(&src, None), "{src}");
        }
    }
    for run in OWN_VALUES {
        let src = program("{ a: 1, set x(v: any) {} }", "", run);
        assert!(!number(&src, None), "{src}");
    }
}

/// The key is one of two constants: each may be the defined one.
#[test]
fn a_key_of_two_names_without_a_getter_is_an_undefined_value() {
    for run in OWN_VALUES {
        let define = "const k: any = String(process.argv.length > 0 ? 'x' : 'y');
             Object.defineProperty(o, k, { enumerable: true, get: undefined });";
        let src = program("{ a: 1 }", define, run);
        assert!(!number(&src, None), "{src}");
    }
}

/// An unknown getter may return anything.
#[test]
fn an_unknown_getter_is_no_number() {
    for (object, key, run) in [
        ("[1, 2, 3]", "1", "o.forEach(cb);"),
        ("{ a: 1 }", "x", OWN_VALUES[0]),
        ("{ a: 1 }", "x", OWN_VALUES[1]),
    ] {
        let define = format!(
            "declare function external(): any; const g: any = external();
             Object.defineProperty(o, '{key}', {{ enumerable: true, get: g }});"
        );
        let src = program(object, &define, run);
        assert!(!number(&src, None), "{src}");
    }
}

#[test]
fn a_getter_keeps_the_number() {
    for d in PRESENT {
        let src = program("[1, 2, 3]", &d.replace('K', "1"), "o.forEach(cb);");
        assert!(number(&src, None), "{src}");
    }
    assert!(number(&program("[1, 2, 3]", "", "o.forEach(cb);"), None));
}

#[test]
fn the_control_misses_the_undefined() {
    let d = MISSING[0].replace('K', "1");
    let src = program("[1, 2, 3]", &d, "o.forEach(cb);");
    assert!(number(&src, Some("nogetter")), "{src}");
}
