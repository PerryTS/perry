//! SKINROOT9 (skin GLTFLoader.js:2345, `gltfExtensions[name] =
//! objectDef.extensions[name]` in `for (const name in ...)`): an any-key
//! store whose key may be `"__proto__"` gives its stored value to a JSON
//! receiver as a prototype (B.2.2.1.2). With the same key value in the read
//! and the store, the prototype is set only when the key is `"__proto__"`,
//! and then the value is `src["__proto__"]`, not `src[<any key>]`.
use super::*;

fn whole(src: &str) -> ProgramFacts {
    // DECISIONS 217: the Node treatment of a computed or copied
    // `__proto__` key (`--allow-computed-proto-writes`); the default is
    // `tests::computed_proto_writes`.
    whole_with(src, true)
}

fn whole_with(src: &str, allow: bool) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    crate::compute(
        &[(path, &hir)],
        &FactsConfig {
            computed_proto_writes: allow,
            ..FactsConfig::default()
        },
    )
}

/// A for-in key over a JSON subject is any String: `JSON.parse` makes an
/// own enumerable `"__proto__"` by CreateDataProperty (25.5.1), which the
/// loop lists (14.7.5.9). So with the flag a store under that key whose
/// value is not the same key's read may relink; without it the program
/// checks the key and nothing does.
fn unnamed_relinks_only_with_the_flag(src: &str) {
    let checked = kept(&whole_with(src, false));
    assert!(!checked.top && checked.funcs == 0, "{checked:?}");
    let node = kept(&whole_with(src, true));
    assert!(node.top || node.funcs >= 1, "{node:?}");
}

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

/// `src` (JSON) inherits `other` = { f: g, c: P }: `src[name]` finds g and
/// P (enumerable, through the chain); `g.tag` is a program function.
/// `body` is the loop body; dst's prototype is read into `r.keptv` (a
/// named read of a JSON object also reads what computed stores wrote under
/// other keys: the prototype is the exact observation).
fn prog(body: &str, pre: &str) -> String {
    format!(
        "const src: any = JSON.parse(process.argv[2]);
         const dst: any = JSON.parse(process.argv[3]);
         const k2: any = process.argv[4];
         class P {{ m() {{}} }}
         function g() {{}}
         (g as any).tag = function h(this: any) {{ (globalThis as any).leak = this; }};
         const other: any = {{ f: g, c: P }};
         Object.setPrototypeOf(src, other);
         {pre}
         for (const name in src) {{ {body} }}
         const r: any = {{ keptv: 0 }};
         r.keptv = Object.getPrototypeOf(dst);
         console.log(String(r.keptv));"
    )
}

// Decision 217 runs the legacy setter for a key known to name it. The
// non-callable value distinguishes the copied source from this evidence.
const ENUM_PROTO: &str = "Object.defineProperty(other, '__proto__', {value: 0, enumerable: true});";

/// The same key local in the read and the store: the prototype given
/// to dst is `src["__proto__"]` (a JSON value, or an enumerable member
/// named `__proto__` on the chain; `other` has none): never g or P, so
/// `dst.tag` finds no program function.
#[test]
fn skinroot9_same_key_store_gives_only_proto_named_value() {
    let pf = whole(&prog("dst[name] = src[name];", ""));
    let k = kept(&pf);
    assert!(!k.top && k.funcs == 0, "{k:?}\n{}", pf.dump_text());
}

/// The same pair through a local version (`const v = src[name]`).
#[test]
fn skinroot9_same_key_via_local() {
    let pf = whole(&prog("const v = src[name]; dst[name] = v;", ""));
    let k = kept(&pf);
    assert!(!k.top && k.funcs == 0, "{k:?}\n{}", pf.dump_text());
}

/// Stays: a different key (name can be "__proto__" while k2 is "f"): the
/// value is `src[k2]`, any member of the chain: g may become the
/// prototype, `dst.tag` may be h.
#[test]
fn keep_skinroot9_different_key_stays_wide() {
    let body = "dst[name] = src[k2];";
    unnamed_relinks_only_with_the_flag(&prog(body, ""));
    let pf = whole(&prog(body, ENUM_PROTO));
    let k = kept(&pf);
    assert!(k.top || k.funcs >= 1, "{k:?}\n{}", pf.dump_text());
}

/// Stays: an explicit `__proto__` store gives g.
#[test]
fn keep_skinroot9_explicit_proto_store() {
    let pf = whole(&prog("", "dst[\"__proto__\"] = g;"));
    let k = kept(&pf);
    assert!(k.top || k.funcs >= 1, "{k:?}\n{}", pf.dump_text());
}

/// Stays: an enumerable own data property named `__proto__` on `other`
/// (defineProperty) is what `src["__proto__"]` finds: g is given.
#[test]
fn keep_skinroot9_enumerable_proto_named_member() {
    let pf = whole(&prog(
        "dst[name] = src[name];",
        "Object.defineProperty(other, \"__proto__\", { value: g, enumerable: true });",
    ));
    let k = kept(&pf);
    assert!(k.top || k.funcs >= 1, "{k:?}\n{}", pf.dump_text());
}

/// Stays (DESIGN §2): `name` is rewritten between the read and the store:
/// two versions of the key, the read's key may be "f" while the store's is
/// "__proto__": g may become dst's prototype.
#[test]
fn keep_skinroot11_key_rewritten_between() {
    let src = prog("const v = src[name]; name = k2; dst[name] = v;", "")
        .replace("for (const name in src)", "for (let name in src)");
    unnamed_relinks_only_with_the_flag(&src);
    let pf = whole(&src.replace(
        "const k2: any = process.argv[4];",
        "const k2: any = process.argv[4] ? '__proto__' : 'f';",
    ));
    let k = kept(&pf);
    assert!(k.top || k.funcs >= 1, "{k:?}\n{}", pf.dump_text());
}

/// Stays: a key that may be an object (a stateful `toString`): two
/// ToPropertyKey calls may give "f" then "__proto__".
#[test]
fn keep_skinroot11_object_key_stays_wide() {
    let pf = whole(&prog(
        "",
        "let n = 0; const ko: any = { toString() { n++; return n > 1 ? \"__proto__\" : \"f\"; } }; dst[ko] = src[ko];",
    ));
    let k = kept(&pf);
    assert!(k.top || k.funcs >= 1, "{k:?}\n{}", pf.dump_text());
}

/// Stays: `v` has two versions (rewritten to g on one path): the stored
/// value is not only `src[name]`.
#[test]
fn keep_skinroot11_value_two_versions() {
    let body = "let v = src[name]; if (k2) v = g; dst[name] = v;";
    unnamed_relinks_only_with_the_flag(&prog(body, ""));
    let pf = whole(&prog(body, ENUM_PROTO));
    let k = kept(&pf);
    assert!(k.top || k.funcs >= 1, "{k:?}\n{}", pf.dump_text());
}

/// SKINROOT13 stays: the copy reads an ARRAY that is not the loop subject
/// (`arr[name]` is an ordinary read): its named read `arr["__proto__"]`
/// finds Object.prototype's accessor, which reads Array.prototype: that
/// may become dst's prototype.
#[test]
fn keep_skinroot13_array_ordinary_read_keeps_accessor() {
    let pf = whole(&prog("dst[name] = arr[name];", "const arr: any = [1, 2];"));
    let k = kept(&pf);
    assert!(
        k.top || k.builtin_objs >= 1 || k.objs.iter().any(|o| o.contains("Array")),
        "{k:?}\n{}",
        pf.dump_text()
    );
}

/// SKINROOT13 stays: a path subject `o.s` is an enumerable read only
/// under F-A's gate; a body that stores into the holder `o` (`o.s = o`)
/// opens it, so the named read is the ordinary one, accessor included,
/// and src's prototype `other` may become dst's.
#[test]
fn keep_skinroot13_forin_path_gate_open_is_wide() {
    let unnamed = prog("dst[name] = o.s[name];", "const o: any = { s: src };")
        .replace("for (const name in src)", "for (const name in o.s)");
    let k = kept(&whole(&unnamed));
    assert!(!k.top && k.funcs == 0 && k.objs.is_empty(), "{k:?}");
    // Gate open. A parsed object may own an enumerable `__proto__`
    // (ECMA-262 25.5.1 CreateDataProperty), the loop then yields that key,
    // and after `o.s = o` the ordinary read `o["__proto__"]` is the
    // accessor of B.2.2.1: `Object.prototype` itself becomes dst's
    // prototype, which the model answers with ⊤ (`Cons::ProtoGiven`).
    let k = kept(&whole(
        &unnamed.replace("dst[name] =", "o.s = o; dst[name] ="),
    ));
    assert!(k.top || k.funcs == 0 && k.objs.is_empty(), "{k:?}");
    let pre = format!(
        "{ENUM_PROTO} class Shifted {{}} const o: any = {{ s: src }}; Object.setPrototypeOf(o, new Shifted());"
    );
    let body = prog("dst[name] = o.s[name];", &pre)
        .replace("for (const name in src)", "for (const name in o.s)");
    let on = kept(&whole(&body));
    let open_body = body.replace("dst[name] = o.s[name];", "o.s = o; dst[name] = o.s[name];");
    let open_pf = whole(&open_body);
    let open = kept(&open_pf);
    assert!(!on.top && on.funcs == 0, "on {on:?}");
    assert!(
        open.top || open.objs.iter().any(|o| !on.objs.contains(o)),
        "on {on:?} open {open:?}\n{}",
        open_pf.dump_text()
    );
}

/// SKINROOT13 stays: a program object subject with a defineProperty'd
/// enumerable own data property `__proto__` holding g: for-in yields
/// "__proto__", `so["__proto__"]` reads g, and the copy gives g.
#[test]
fn keep_skinroot13_defined_enumerable_proto_is_given() {
    let pf = whole(&prog(
        "",
        "const so: any = { a: 1 }; Object.defineProperty(so, \"__proto__\", { value: g, enumerable: true }); for (const nm in so) { dst[nm] = so[nm]; }",
    ));
    let k = kept(&pf);
    assert!(k.top || k.funcs >= 1, "{k:?}\n{}", pf.dump_text());
}

/// A primitive arm supplies generic String keys. An object arm can supply
/// a concrete enumerable name even after the generic store was processed.
#[test]
fn a_mixed_for_in_subject_keeps_its_enumerable_proto_key() {
    for enumerable in [false, true] {
        let pre = format!("const so: any = {{ a: 1 }}; Object.defineProperty(so, '__proto__', {{ value: g, enumerable: {enumerable} }});
            const subject: any = process.argv.length > 3 ? so : process.argv[4];
            for (const k in subject) {{ dst[k] = subject[k]; }}");
        let facts = kept(&whole(&prog("", &pre)));
        assert!(!facts.top, "{facts:?}");
        // The loop's other keys are any String to the model: with the flag
        // one may spell `"__proto__"`, so the non-enumerable case is not
        // told apart here (the checked default is: no relink).
        assert!(facts.funcs == 1 || !enumerable, "{facts:?}");
        let checked = kept(&whole_with(&prog("", &pre), false));
        assert!(!checked.top && checked.funcs == 0, "{checked:?}");
    }
}

/// Named own properties on arrays and collections are independent of
/// their indexed elements and internal entries.
#[test]
fn enumerable_named_keys_on_index_and_collection_subjects() {
    for birth in ["[]", "new Map()"] {
        for enumerable in [false, true] {
            let code = format!("const subject: any = {birth};
                Object.defineProperty(subject, '__proto__', {{ value: g, enumerable: {enumerable} }});
                for (const k in subject) {{ dst[k] = subject[k]; }}");
            let facts = kept(&whole(&prog("", &code)));
            assert!(!facts.top, "{birth} {enumerable}: {facts:?}");
            // As above: with the flag the loop's other keys may spell
            // `"__proto__"` to the model.
            assert!(
                facts.funcs == 1 || !enumerable,
                "{birth} {enumerable}: {facts:?}"
            );
            let checked = kept(&whole_with(&prog("", &code), false));
            assert!(
                !checked.top && checked.funcs == 0,
                "{birth} {enumerable}: {checked:?}"
            );
        }
    }
}

/// Looking up the legacy accessor on a native constructor does not
/// create an enumerable own property on that constructor.
#[test]
fn reading_a_native_function_field_keeps_it_out_of_enumeration() {
    for enumerable in [false, true] {
        let pre = format!(
            "const so: any = {{ a: 1 }};
            Object.defineProperty(so, '__proto__', {{ value: g, enumerable: {enumerable} }});
            const proto = Object.getPrototypeOf(Object);
            console.log(proto === Function.prototype);
            const subject: any = process.argv.length > 3 ? so : Object;
            for (const k in subject) {{ dst[k] = g; }}"
        );
        let facts = kept(&whole(&prog("", &pre)));
        assert!(!facts.top, "{facts:?}");
        // The loop's other keys are any String to the model: with the flag
        // one may spell `"__proto__"`, so the non-enumerable case is not
        // told apart here (the checked default is: no relink).
        assert!(facts.funcs == 1 || !enumerable, "{facts:?}");
        let checked = kept(&whole_with(&prog("", &pre), false));
        assert!(!checked.top && checked.funcs == 0, "{checked:?}");
    }
}
