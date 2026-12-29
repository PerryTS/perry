// R-TA-KEY-MISS (`derive::ta_key_miss`, `ModuleBindings::ta_key_miss`): an
// element read of a typed array whose key may be `undefined` is published
// only while nothing on the receiver or its chain can hold a property named
// "undefined". One test per condition of the rule; every refusal is asserted
// by its reason (the dump's `# quiet kind=ta-key-miss` line), so no case
// passes for another condition's sake.
use super::*;
use perry_hir::Module;

/// The site's verdict: "quiet" (published), "none" (no entry: the key holds
/// no `undefined`) or the refusal's reason.
fn verdict_in(src: &str, site: &str, sabotage: Option<&str>, dynamic: bool) -> String {
    verdict_of(src, site, sabotage, dynamic, false, None)
}

/// `inline`: after the transform's inlining, whose clones keep the source
/// offset, so one site has several HIR copies.
fn verdict_of(
    src: &str,
    site: &str,
    sabotage: Option<&str>,
    dynamic: bool,
    inline: bool,
    order: Option<crate::model::WlOrder>,
) -> String {
    let path = "a.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let mut hir = perry_hir::lower_module(&module, "a", &path).expect("lowers");
    if inline {
        let (a, b, c) = Default::default();
        perry_transform::inline_functions(&mut hir, &a, &b, &c);
    }
    let h: Vec<(String, Module)> = vec![(path, hir)];
    let list: Vec<(String, &Module)> = h.iter().map(|(p, m)| (p.clone(), m)).collect();
    let cfg = FactsConfig {
        diagnostics: true,
        sabotage: sabotage.map(str::to_string),
        dynamic_code: dynamic.then(|| "test linked interpreter".into()),
        wl_order: order,
        ..Default::default()
    };
    let pf = crate::compute(&list, &cfg);
    let at = src.find(site).expect("site") as u32 + 1;
    let head = format!("# quiet kind=ta-key-miss module=0 offset={at} ");
    let lines: Vec<&str> = pf
        .rep_probe
        .iter()
        .filter_map(|l| l.strip_prefix(head.as_str()))
        .collect();
    let v = match lines[..] {
        [] => "none".to_string(),
        ["verdict=quiet"] => "quiet".to_string(),
        [l] => l.strip_prefix("refused=").expect("a refusal").to_string(),
        _ => panic!("two lines for one site: {lines:?}"),
    };
    // The binding is the dump's verdict.
    let bound = pf.bindings_for("a.ts").unwrap().ta_key_miss.contains(&at);
    assert_eq!(bound, v == "quiet", "{src}");
    v
}

/// The read `t[s[i]]`: `s[i]` is a byte or, past the end, `undefined`.
const HEAD: &str =
    "const t = new Uint8Array(8);\nconst s = new Uint8Array(4);\nconst w: any = t;\n";
const READ: &str =
    "\nfunction f(i: number) { return t[s[i]]; }\nconsole.log(f(1), f(Date.now() & 15));\n";
/// A key that is a byte or `undefined`.
const KEY: &str = "const k: any = s[Date.now() & 15];";

fn verdict(middle: &str) -> String {
    verdict_in(&format!("{HEAD}{middle}{READ}"), "t[s[i]]", None, false)
}

/// The same read under a key no typed array gave: what the program does to
/// a prototype cannot widen it, so each refusal is the chain's own.
const READ_K: &str = "\nfunction f(i: number) { const k: any = i > 3 ? undefined : i; return t[k]; }\nconsole.log(f(1), f(Date.now() & 15));\n";

fn verdict_k(middle: &str) -> String {
    verdict_in(&format!("{HEAD}{middle}{READ_K}"), "t[k]", None, false)
}

/// Every case of `cases` (name, source, verdict wanted) at once.
fn check(cases: Vec<(String, String, &str)>) {
    let bad: Vec<String> = cases
        .into_iter()
        .filter_map(|(what, got, want)| (got != want).then(|| format!("{what}: {got}, not {want}")))
        .collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn key_miss_published_for_an_untouched_chain() {
    let src = format!("{HEAD}{READ}");
    check(vec![
        ("plain".into(), verdict(""), "quiet"),
        ("plain, a key of the program".into(), verdict_k(""), "quiet"),
        // A Number key alone needs no claim: the inner read has no entry.
        (
            "number key".into(),
            verdict_in(&src, "s[i]", None, false),
            "none",
        ),
        // Stores under other names and under Numbers change nothing.
        (
            "other names".into(),
            verdict(
                "w.other = 7; t[1] = 2; w[\"null\"] = 3; w[s[1]] = 4; for (let i = 0; i < t.length; i++) t[i] = s[i & 3] + i; t.set(s); t.fill(1, 2); Object.assign(t, { other: 1 });",
            ),
            "quiet",
        ),
    ]);
}

/// The ways a program gives an object `h` a property "undefined": a write
/// the model records by name, and each write it does not (a computed key,
/// a copied or described property, a reflective write).
fn writes(h: &str) -> Vec<(&'static str, String)> {
    vec![
        ("named", format!("const h: any = {h}; h.undefined = 7;")),
        (
            "quoted",
            format!("const h: any = {h}; h[\"undefined\"] = 7;"),
        ),
        (
            "computed undefined",
            format!("const h: any = {h}; {KEY} h[k] = 7;"),
        ),
        (
            "computed string",
            format!("const h: any = {h}; h[process.argv[2]] = 7;"),
        ),
        (
            "getter",
            format!("Object.defineProperty({h}, \"undefined\", {{ get() {{ return 5; }} }});"),
        ),
        (
            "setter",
            format!("Object.defineProperty({h}, \"undefined\", {{ set(v: any) {{}} }});"),
        ),
        (
            "data define",
            format!("Object.defineProperty({h}, \"undefined\", {{ value: 7 }});"),
        ),
        (
            "define unknown key",
            format!("Object.defineProperty({h}, process.argv[2], {{ value: 7 }});"),
        ),
        (
            "define undefined key",
            format!("{KEY} Object.defineProperty({h}, k, {{ value: 7 }});"),
        ),
        (
            "defineProperties",
            format!("Object.defineProperties({h}, {{ undefined: {{ value: 7 }} }});"),
        ),
        (
            "defineProperties getter",
            format!("Object.defineProperties({h}, {{ undefined: {{ get() {{ return 5; }} }} }});"),
        ),
        (
            "defineProperties unknown",
            format!("Object.defineProperties({h}, JSON.parse(process.argv[2]));"),
        ),
        ("assign", format!("Object.assign({h}, {{ undefined: 7 }});")),
        (
            "assign unknown",
            format!("Object.assign({h}, JSON.parse(process.argv[2]));"),
        ),
        (
            "assign computed",
            format!("Object.assign({h}, {{ [process.argv[2]]: 7 }});"),
        ),
        (
            "assign undefined key",
            format!("{KEY} Object.assign({h}, {{ [k]: 7 }});"),
        ),
        (
            "assign getter source",
            format!("Object.assign({h}, {{ get undefined() {{ return 7; }} }});"),
        ),
        (
            "assign unknown object",
            format!("Object.assign({h}, (globalThis as any)[process.argv[2]]);"),
        ),
        (
            "assign spread",
            format!("Object.assign({h}, ...JSON.parse(process.argv[2]));"),
        ),
        (
            "assign proxy source",
            format!(
                "Object.assign({h}, new Proxy({{}}, {{ ownKeys: () => [\"undefined\"], getOwnPropertyDescriptor: () => ({{ value: 7, enumerable: true, configurable: true }}), get: () => 7 }}));"
            ),
        ),
        (
            "assign map entries",
            format!("Object.assign({h}, Object.fromEntries([[process.argv[2], 7]]));"),
        ),
        (
            "reflect apply",
            format!("Reflect.apply(Object.assign, null, [{h}, JSON.parse(process.argv[2])]);"),
        ),
        (
            "assign call",
            format!("Object.assign.call(null, {h}, JSON.parse(process.argv[2]));"),
        ),
        (
            "held assign",
            format!("const asg = Object.assign; asg({h}, JSON.parse(process.argv[2]));"),
        ),
        (
            "reflect set",
            format!("Reflect.set({h}, \"undefined\", 7);"),
        ),
        (
            "reflect set unknown key",
            format!("Reflect.set({h}, process.argv[2], 7);"),
        ),
        (
            "reflect set undefined key",
            format!("{KEY} Reflect.set({h}, k, 7);"),
        ),
        (
            "reflect define",
            format!("Reflect.defineProperty({h}, \"undefined\", {{ value: 7 }});"),
        ),
        (
            "legacy getter",
            format!("const h: any = {h}; h.__defineGetter__(\"undefined\", () => 5);"),
        ),
        (
            "reflect set receiver",
            format!("Reflect.set({{}}, \"undefined\", 7, {h});"),
        ),
        (
            "this store",
            format!("function g(this: any) {{ this.undefined = 7; }} g.call({h});"),
        ),
        (
            "bound this store",
            format!("function g(this: any) {{ this.undefined = 7; }} g.bind({h})();"),
        ),
        (
            "super store",
            format!("const o = {{ m() {{ super.undefined = 7; }} }}; o.m.call({h});"),
        ),
        (
            "field by return override",
            format!(
                "class A {{ constructor() {{ return {h} as any; }} }} class B extends A {{ undefined = 7; }} new B();"
            ),
        ),
        (
            "setter receiver",
            format!(
                "const o = {{ set x(v: any) {{ (this as any).undefined = v; }} }}; Reflect.set(o, \"x\", 7, {h});"
            ),
        ),
    ]
}

#[test]
fn key_miss_refused_by_an_own_property() {
    // Every row, a copy of keys the model does not name among them, is a
    // recorded own write of the receiver that may name the key: such a copy
    // onto a builtin object is one under any key (rule ASSIGN-KEY).
    check(
        writes("t")
            .into_iter()
            .map(|(what, middle)| {
                (
                    what.to_string(),
                    verdict_k(&middle),
                    "own:may-hold-the-name",
                )
            })
            .collect(),
    );
}

/// `Object.assign` from an Array stores its elements under index keys (rule
/// R-ASSIGN-INDEX), which never spell the name; another own key may.
#[test]
fn key_miss_and_a_copy_of_an_array() {
    let copy = |decl: &str| {
        verdict_k(&format!(
            "const a: any = [1, 2];\n{decl}\nObject.assign(t, a);"
        ))
    };
    assert_eq!(copy(""), "quiet");
    for decl in [
        "a.undefined = 7;",
        "a[process.argv[2]] = 7;",
        "Object.assign(a, JSON.parse(process.argv[2]));",
    ] {
        let v = copy(decl);
        assert!(v.starts_with("own:"), "{decl}: {v}");
    }
}

#[test]
fn key_miss_refused_by_each_holder_however_written() {
    // "undefined" is writable on a kind's prototype and on
    // %TypedArray%.prototype: the recorded write refuses.
    let mut cases = Vec::new();
    for holder in [
        "Uint8Array.prototype",
        "Object.getPrototypeOf(t)",
        "w.__proto__",
        "w.constructor.prototype",
        "Object.getPrototypeOf(Uint8Array.prototype)",
        "Object.getPrototypeOf(Int8Array.prototype)",
        "Object.prototype",
    ] {
        for (what, middle) in writes(holder) {
            // A `JSON.parse` result holds no function (25.5.1), so it defines
            // no accessor (6.2.6.5 step 7.b) and nothing of it runs on the
            // array: the write to the chain refuses. Of a holder that is a
            // value of the program the analysis does not know that.
            let named = matches!(holder, "Uint8Array.prototype" | "Object.prototype");
            let want = match what {
                "defineProperties unknown" if !named => "own:may-hold-the-name",
                _ => "chain:written",
            };
            cases.push((format!("{holder} {what}"), verdict_k(&middle), want));
        }
    }
    check(cases);
}

#[test]
fn key_miss_refused_by_a_changed_chain() {
    check(
        [
            ("receiver", "Object.setPrototypeOf(t, { undefined: 7 });"),
            ("receiver proxy", "Object.setPrototypeOf(t, new Proxy({}, { get: () => 9 }));"),
            ("receiver __proto__", "w.__proto__ = { undefined: 7 };"),
            ("receiver reflect", "Reflect.setPrototypeOf(t, { undefined: 7 });"),
            ("kind prototype", "Object.setPrototypeOf(Uint8Array.prototype, { undefined: 7 });"),
            (
                "kind prototype proxy",
                "Object.setPrototypeOf(Uint8Array.prototype, new Proxy({}, { get: () => 9 }));",
            ),
            (
                "shared prototype",
                "Object.setPrototypeOf(Object.getPrototypeOf(Uint8Array.prototype), { undefined: 7 });",
            ),
        ]
        .into_iter()
        .map(|(what, middle)| {
            let want = match what.starts_with("receiver") {
                true => "own:may-hold-the-name",
                false => "chain:relinked",
            };
            (what.to_string(), verdict_k(middle), want)
        })
        .collect(),
    );
}

#[test]
fn key_miss_refused_through_an_unknown_alias() {
    // The written object may be the prototype; the key is unknown.
    check(vec![(
        "alias".into(),
        verdict_k(
            "const o: any = process.argv.length > 2 ? Uint8Array.prototype : {}; o[process.argv[2]] = 7;",
        ),
        "chain:written",
    )]);
}

#[test]
fn key_miss_refused_when_the_array_reaches_unknown_code() {
    let a = format!("{HEAD}new Function(\"a\", process.argv[2])(t);{READ}");
    let b = format!("{HEAD}(globalThis as any).held = t; eval(process.argv[2]);{READ}");
    check(vec![
        // The array is an argument of unknown code: it escaped.
        (
            "argument".into(),
            verdict_in(&a, "t[s[i]]", None, true),
            "own:may-hold-the-name",
        ),
        // Unknown code that reads the global: the key's node is dropped.
        (
            "global".into(),
            verdict_in(&b, "t[s[i]]", None, true),
            "key:dropped",
        ),
    ]);
}

#[test]
fn key_miss_refused_for_other_key_kinds_and_receivers() {
    let read = |decl: &str| {
        let src = format!("{HEAD}{decl}\nconsole.log(w[k]);\n");
        verdict_in(&src, "w[k]", None, false)
    };
    // The positive shape of this harness; a BigInt beside it leaves the claim
    // about `undefined` as it is.
    let mut cases = vec![("byte or undefined".to_string(), read(KEY), "quiet")];
    let bigint = read("const k: any = process.argv.length > 2 ? 1n : s[9];");
    cases.push(("bigint".to_string(), bigint, "quiet"));
    for (what, decl) in [
        (
            "null",
            "const k: any = process.argv.length > 2 ? null : s[9];",
        ),
        (
            "boolean",
            "const k: any = process.argv.length > 2 ? true : s[9];",
        ),
        (
            "string",
            "const k: any = process.argv.length > 2 ? \"1\" : s[9];",
        ),
        (
            "unknown string",
            "const k: any = process.argv.length > 2 ? process.argv[2] : s[9];",
        ),
        (
            "symbol",
            "const k: any = process.argv.length > 2 ? Symbol.iterator : s[9];",
        ),
        (
            "object",
            "const k: any = process.argv.length > 2 ? {} : s[9];",
        ),
    ] {
        cases.push((what.to_string(), read(decl), "key:not-number-or-undefined"));
    }
    // A receiver that may be a plain Array, a Proxy, a Buffer, or a subclass
    // instance.
    for (what, recv, want) in [
        (
            "array",
            "const r: any = process.argv.length > 2 ? t : [1, 2];",
            "receiver:not-typed-array",
        ),
        (
            "proxy",
            "const r: any = process.argv.length > 2 ? t : new Proxy(t, {});",
            "receiver:not-typed-array",
        ),
        (
            "buffer",
            "const r: any = Buffer.alloc(8);",
            "receiver:not-typed-array",
        ),
        (
            "unknown",
            "const r: any = JSON.parse(process.argv[2]);",
            "receiver:primitive",
        ),
        (
            "bare subclass",
            "class X extends Uint8Array {}\nconst r: any = new X(4);",
            "receiver:top",
        ),
        (
            "subclass field",
            "class X extends Uint8Array { undefined = 7; }\nconst r: any = new X(4);",
            "receiver:top",
        ),
        (
            "other kind",
            "const r: any = process.argv.length > 2 ? t : new Float64Array(4);",
            "quiet",
        ),
        (
            "null too",
            "const r: any = process.argv.length > 2 ? t : null;",
            "quiet",
        ),
        (
            "data view",
            "const r: any = new DataView(t.buffer);",
            "receiver:not-typed-array",
        ),
        (
            "subclass",
            "class X extends Uint8Array {}\n(X.prototype as any).undefined = 7;\nconst r: any = new X(4);",
            "receiver:top",
        ),
    ] {
        let src = format!("{HEAD}{recv}\n{KEY}\nconsole.log(r[k]);\n");
        cases.push((
            what.to_string(),
            verdict_in(&src, "r[k]", None, false),
            want,
        ));
    }
    check(cases);
}

#[test]
fn key_miss_judges_a_view_by_its_own_stores() {
    let both = |middle: &str| {
        let src = format!(
            "{HEAD}const v = t.subarray(2);\nconst x: any = v;\n{middle}\nfunction f(i: number) {{ return t[s[i]]; }}\nfunction g(i: number) {{ return v[s[i]]; }}\nconsole.log(f(Date.now() & 15), g(Date.now() & 15));\n"
        );
        (
            verdict_in(&src, "t[s[i]]", None, false),
            verdict_in(&src, "v[s[i]]", None, false),
        )
    };
    let own = "own:may-hold-the-name".to_string();
    let quiet = "quiet".to_string();
    assert_eq!(both(""), (quiet.clone(), quiet.clone()));
    assert_eq!(both("x.undefined = 7;"), (quiet.clone(), own.clone()));
    assert_eq!(both("w.undefined = 7;"), (own, quiet));
}

/// The key read from a view: the solve holds NUM | BIGINT for its element.
#[test]
fn key_miss_published_for_a_key_read_from_a_view() {
    let read = |middle: &str| {
        let src = format!(
            "{HEAD}{middle}const v = s.subarray(1);\nfunction f(i: number) {{ return t[v[i]]; }}\nconsole.log(f(1), f(Date.now() & 15));\n"
        );
        verdict_in(&src, "t[v[i]]", None, false)
    };
    check(vec![
        ("view key".into(), read(""), "quiet"),
        (
            "own".into(),
            read("w.undefined = 7;\n"),
            "own:may-hold-the-name",
        ),
    ]);
}

#[test]
fn key_miss_sabotage_claims_the_key_kinds_alone() {
    let src = format!("{HEAD}w.undefined = 7;{READ}");
    let k = format!(
        "{HEAD}const k: any = process.argv.length > 2 ? \"1\" : s[9];\nconsole.log(w[k]);\n"
    );
    check(vec![
        (
            "honest".into(),
            verdict_in(&src, "t[s[i]]", None, false),
            "own:may-hold-the-name",
        ),
        (
            "claimed".into(),
            verdict_in(&src, "t[s[i]]", Some("takeymiss"), false),
            "quiet",
        ),
        // The control never claims a key that may be a String.
        (
            "string key".into(),
            verdict_in(&k, "w[k]", Some("takeymiss"), false),
            "key:not-number-or-undefined",
        ),
    ]);
}

/// Two calls of `get`, each inlined: the read `a[i]` has two HIR copies that
/// run (and the original body, which does not). The fact is per offset, so
/// a copy whose key holds no `undefined` is judged like the other.
#[test]
fn key_miss_judges_every_inlined_copy_of_the_key() {
    let two = |decl: &str, second: &str, dynamic: bool| {
        let src = format!(
            "{HEAD}{decl}\nfunction get(a: any, i: any) {{ return a[i]; }}\nconst u: any = s[Date.now() & 15];\nconst x = get(t, u);\nconst y = get(t, {second});\nconsole.log(x, y);\n"
        );
        verdict_of(&src, "a[i]", None, dynamic, true, None)
    };
    // A property of an object unknown code holds, beside that object: the
    // node keeps the unknown value and leaves the object out (`dropped`).
    let held = "const o: any = {};\nnew Function(\"a\", process.argv[2])(o);\nconst d: any = process.argv.length > 2 ? o : o.x;\nconst n: any = d ?? 1;";
    check(vec![
        ("the same key".into(), two("", "u", false), "quiet"),
        ("a Number".into(), two("", "3", false), "quiet"),
        (
            "a String".into(),
            two("", "\"length\"", false),
            "key:not-number-or-undefined",
        ),
        (
            "unknown String".into(),
            two("", "process.argv[2]", false),
            "key:not-number-or-undefined",
        ),
        (
            "an object".into(),
            two("", "{}", false),
            "key:not-number-or-undefined",
        ),
        (
            "a Symbol".into(),
            two("", "Symbol.iterator", false),
            "key:not-number-or-undefined",
        ),
    ]);
    // The unknown value and the object it may be: which copy is judged first
    // depends on the solve's order, and either condition refuses the read.
    // `n` is never `undefined`: only the first copy has the kind.
    for key in ["d", "n"] {
        let got = two(held, key, true);
        assert!(
            ["key:dropped", "key:not-number-or-undefined"].contains(&got.as_str()),
            "{key}: {got}"
        );
    }
}

/// A function nobody calls: every receiver copy of its read holds nothing,
/// so no (receiver, key) pair is judged on an object.
#[test]
fn key_miss_refused_without_a_receiver() {
    let src =
        format!("{HEAD}{READ}const k: any = s[9];\nfunction never(e: any) {{ return e[k]; }}\n");
    check(vec![
        (
            "live".into(),
            verdict_in(&src, "t[s[i]]", None, false),
            "quiet",
        ),
        (
            "no receiver".into(),
            verdict_in(&src, "e[k]", None, false),
            "receiver:empty",
        ),
    ]);
}

/// The written object is an own object or a holder of the chain: every way
/// of writing refuses, in every order of the solve.
#[test]
fn key_miss_refused_by_a_holder_mixed_with_an_object() {
    use crate::model::WlOrder;
    let mut cases = Vec::new();
    for holder in [
        "Uint8Array.prototype",
        "Object.getPrototypeOf(Uint8Array.prototype)",
        "Object.prototype",
    ] {
        let p = format!(
            "const c: any = {{ a: process.argv.length > 99 }};\nconst p: any = c.a ? c : {holder};\n"
        );
        for (what, write) in [
            ("named", "p[\"undefined\"] = 7;"),
            (
                "computed",
                "p[process.argv.length > 99 ? \"x\" : \"undef\" + \"ined\"] = 7;",
            ),
            ("undefined key", "const k: any = s[9]; p[k] = 7;"),
            (
                "getter",
                "Object.defineProperty(p, \"undefined\", { get() { return 7; }, configurable: true });",
            ),
            ("assign", "Object.assign(p, { undefined: 7 });"),
            (
                "assign unknown",
                "Object.assign(p, JSON.parse(process.argv[2]));",
            ),
            ("relink", "Object.setPrototypeOf(p, { undefined: 7 });"),
        ] {
            let want = match what {
                "relink" => "chain:relinked",
                _ => "chain:written",
            };
            let src = format!("{HEAD}{p}{write}{READ_K}");
            for (name, order) in [
                ("fifo", WlOrder::Fifo),
                ("lifo", WlOrder::Lifo),
                ("shuffle", WlOrder::Shuffle(7)),
            ] {
                let got = verdict_of(&src, "t[k]", None, false, false, Some(order));
                cases.push((format!("{holder} {what} {name}"), got, want));
            }
        }
    }
    check(cases);
}
