//! ENUM3: a store under a for-in key, `T[k] = v` inside `for (k in s)`,
//! writes only keys the for-in may yield: the enumerable String keys of `s`
//! and its chain (ECMA-262 14.7.5.9 EnumerateObjectProperties, 14.7.5.10).
//! Over a program object those are the names written on it, never
//! `Object.prototype.valueOf` or `toString` (non-enumerable, clause 18,
//! 20.1.3), so a built-in function stored that way is never ToPrimitive's
//! callee on `T` (three.js `Material.setValues`). Any value whose keys are
//! unknown keeps the any-String store.
use super::*;

fn mat(lp: &str, subject: &str, pre: &str) -> ProgramFacts {
    facts(&format!(
        "class Mat {{
           color: any = 1;
           name: string = \"m\";
           setValues(v: any) {{ {lp} }}
         }}
         {pre}
         const mat: any = new Mat();
         mat.setValues({subject});
         console.log(`${{mat}}`, mat + \"\", mat.name);"
    ))
}

const LOOP: &str =
    "for (const k in v) { const nv = v[k]; if (nv === undefined) continue; this[k] = nv; }";

#[test]
fn for_in_key_store_over_a_literal_names_only_its_keys() {
    let pf = mat(LOOP, "{ color: new Function(process.argv[3])() }", "");
    let m = tmpl(&pf, "Mat");
    assert_eq!(
        m.escape, None,
        "a for-in key store wrote a builtin into valueOf/toString"
    );
    let name = field(m, "name").kind.clone();
    assert!(!name.top, "mat.name {name:?}");
    // The key alone decides: the stored value need not be `v[k]`.
    let pf = mat(
        "for (const k in v) { this[k] = new Function(process.argv[3])(); }",
        "{ color: 1 }",
        "",
    );
    assert_eq!(tmpl(&pf, "Mat").escape, None);
}

#[test]
fn for_in_key_store_keys_unknown_stay_any() {
    // A JSON.parse object: any key, `valueOf` among them.
    let pf = mat(
        LOOP,
        "{ color: new Function(process.argv[3])(), ...JSON.parse(process.argv[2]) }",
        "",
    );
    let e1 = tmpl(&pf, "Mat").escape.clone();
    // Unknown code's object.
    let pf = mat(LOOP, "new Function(process.argv[2])()", "");
    let e2 = tmpl(&pf, "Mat").escape.clone();
    // A subject written under an unknown key.
    let pf = mat(
        LOOP,
        "s",
        "const s: any = { color: 1 }; s[process.argv[2]] = new Function(process.argv[3])();",
    );
    let e3 = tmpl(&pf, "Mat").escape.clone();
    // The key variable reassigned in the body.
    let pf = mat(
        "for (let k in v) { const nv = v[k]; k = process.argv[2]; this[k] = nv; }",
        "{ color: new Function(process.argv[3])() }",
        "",
    );
    let e4 = tmpl(&pf, "Mat").escape.clone();
    eprintln!("controls {e1:?} {e2:?} {e3:?} {e4:?}");
    assert!(e1.is_some() && e2.is_some() && e3.is_some() && e4.is_some());
}

#[test]
fn for_in_key_store_gains_keys_written_later() {
    // A key the subject gains after the loop's store applied is stored too.
    let pf = facts(
        "class R { v: any; constructor(v: any) { this.v = v; } }
         class K { x = 1; }
         function copy(t: any, s: any): any { for (const k in s) { t[k] = s[k]; } return t; }
         const s: any = { a: 1 };
         const out: any = copy({}, s);
         s.late = new K();
         copy(out, s);
         const r = new R(out.late);
         console.log(r.v);",
    );
    let k = field(tmpl(&pf, "R"), "v").kind.clone();
    assert!(k.objs.iter().any(|o| o.ends_with(":K")), "out.late {k:?}");
}

/// The store whose key alone decides: an unknown function under each key.
const KEY_LOOP: &str = "for (const k in v) { this[k] = new Function(process.argv[3])(); }";

#[test]
fn for_in_key_store_skips_names_only_read() {
    // `valueOf` and `toString` are read on the subject, never written: a
    // [[Get]] makes no property (ECMA-262 10.1.8.1), so no key of the loop.
    let pf = mat(
        KEY_LOOP,
        "s",
        "const s: any = { color: 1 }; console.log(s.valueOf(), s.toString(), `${s}`, s.hasOwnProperty(\"color\"));",
    );
    assert_eq!(tmpl(&pf, "Mat").escape, None, "a name only read was stored");
}

#[test]
fn for_in_key_store_skips_class_methods_and_accessors() {
    // A class body's methods and accessors are non-enumerable (15.7.14,
    // 10.2.8): a for-in over its instance yields only `color`. Today a
    // class-instance subject still stores under any String key (its chain
    // is not covered: PEELK30 open), so the check is that a method or an
    // accessor adds nothing to what the field alone gives.
    let e = |pre: &str| tmpl(&mat(KEY_LOOP, "s", pre), "Mat").escape.clone();
    let base = e("class Src { color = 1; } const s: any = new Src();");
    assert_eq!(
        e(
            "class Src { color = 1; valueOf() { return 1; } } const s: any = new Src(); console.log(s.valueOf());"
        ),
        base
    );
    assert_eq!(
        e(
            "class Src { color = 1; get toString() { return () => \"s\"; } } const s: any = new Src(); console.log(s.toString());"
        ),
        base
    );
    // Control: valueOf/toString written as fields of a literal are keys.
    let pf = mat(
        KEY_LOOP,
        "s",
        "const s: any = { color: 1 }; s.valueOf = () => 1; s.toString = () => \"s\";",
    );
    assert!(
        tmpl(&pf, "Mat").escape.is_some(),
        "written valueOf/toString must be stored"
    );
}

#[test]
fn for_in_key_store_any_store_covers_named_stores() {
    // Two calls: a literal subject and an object from unknown code. The any-String
    // store of the unknown subject still decides (valueOf may be written),
    // and the named store of the literal still lands in `name`.
    let pf = mat(
        LOOP,
        "{ name: 5 }); mat.setValues(new Function(process.argv[2])()",
        "",
    );
    let m = tmpl(&pf, "Mat");
    assert!(
        m.escape.is_some(),
        "the any-String store of an unknown subject must decide"
    );
    let name = &field(m, "name").kind;
    assert!(
        name.top || name.prims & crate::model::prim::NUM != 0,
        "mat.name {name:?}"
    );
}

#[test]
fn for_in_key_store_skips_names_read_through_a_builtin_chain() {
    // A primitive read under `valueOf`, `toString`, `byteLength` looks the
    // key up its chain up to Object.prototype: a [[Get]] makes no property
    // there (ECMA-262 10.1.8.1 OrdinaryGet), so a for-in over a literal,
    // whose chain is Object.prototype, still yields only `color`.
    let ta = "const p: any = process.argv.length; console.log(p.valueOf(), p.toString(), `${p}`, p.byteLength);";
    let st = "for (const k in v) { this[k] = new Function(process.argv[3])(); }";
    let pf = mat(st, "{ color: 1 }", ta);
    assert_eq!(
        tmpl(&pf, "Mat").escape,
        None,
        "a name only read on a builtin chain was stored"
    );
    // Control: a program store onto Object.prototype is an enumerable key
    // of every literal's chain (unknown code writing there is DEC 250's).
    let c1 = mat(
        st,
        "{ color: 1 }",
        &format!("{ta} (Object.prototype as any).valueOf = () => 1;"),
    );
    let e1 = tmpl(&c1, "Mat").escape.clone();
    eprintln!("controls {e1:?}");
    assert!(e1.is_some());
}

/// FORIN-SAMEKEY: `D[k] = S[k]` under the loop's own key stores, per
/// iteration, S.[[Get]](K) under that same K (ECMA-262 14.7.5.9/10, 7.1.19,
/// 13.15.2). With several subjects and keys no name lists (react's
/// `for (propName in props) "ref" !== propName && (newProps[propName] =
/// props[propName])`), a named read on the copy reads that key of the
/// subjects and their unknown-key values: never another subject's other
/// fields, nor a value of a subject whose keys are unknown under a name.
#[test]
fn for_in_same_key_copy_keeps_each_key() {
    let pf = facts(
        "class R { v: any; constructor(v: any) { this.v = v; } }
         class K { x = 1; }
         function copy(props: any): any {
           const d: any = {};
           for (const k in props) \"ref\" !== k && (d[k] = props[k]);
           return d;
         }
         const a: any = { label: new K(), ref: 1 };
         a[process.argv[2]] = 5;
         const b: any = { other: new Function(process.argv[3])() };
         const r1 = copy(a);
         copy(b);
         copy([1, 2]);
         const r = new R(r1.label);
         console.log(r.v, r1.other);",
    );
    let k = field(tmpl(&pf, "R"), "v").kind.clone();
    assert!(
        !k.top,
        "a named read on the copy took another key's value: {k:?}"
    );
    assert!(k.objs.iter().any(|o| o.ends_with(":K")), "r1.label {k:?}");
}

/// FORIN-SAMEKEY: the copy keeps what the subject holds under keys no name
/// lists (its any-key field) and every value of a subject whose keys are
/// unknown (unknown code's object): those stay under any key.
#[test]
fn for_in_same_key_copy_keeps_unknown_keys() {
    let pf = facts(
        "class R { v: any; constructor(v: any) { this.v = v; } }
         class K { x = 1; }
         function copy(props: any): any {
           const d: any = {};
           for (const k in props) d[k] = props[k];
           return d;
         }
         const a: any = { label: 1 };
         a[process.argv[2]] = new K();
         const r1 = copy(a);
         const r = new R(r1.label);
         const u = copy(new Function(process.argv[3])());
         console.log(r.v, new R(u.label).v);",
    );
    let k = field(tmpl(&pf, "R"), "v").kind.clone();
    assert!(
        k.objs.iter().any(|o| o.ends_with(":K")),
        "unknown-key value lost: {k:?}"
    );
    assert!(k.top, "unknown code's object under a name: {k:?}");
}

/// FORIN-HEADKEY: a head that assigns a `var` declared elsewhere
/// (`for (k in …)`, react's createElement) binds the iteration's key before
/// the body (ECMA-262 14.7.5.7 PutValue), and a comma subject is its last
/// operand (13.16.1): the copies are per key of the head's value, not every
/// value of the re-assigned local `n` (a Number's chain) under every key.
#[test]
fn for_in_head_assign_copy_keeps_each_key() {
    let pf = facts(
        "class R { v: any; constructor(v: any) { this.v = v; } }
         class Q { v: any; constructor(v: any) { this.v = v; } }
         class K { x = 1; }
         function make(type: any, config: any): any {
           var k: any, props: any = {}, key: any = null;
           if (null != config)
             for (k in (void 0 !== config.key && (key = \"\" + config.key), config))
               \"key\" !== k && (props[k] = config[k]);
           var n: any = arguments.length - 2;
           if (1 === n) props.children = key;
           if (type && type.defaultProps)
             for (k in ((n = type.defaultProps), n)) void 0 === props[k] && (props[k] = n[k]);
           return props;
         }
         function T() {}
         (T as any).defaultProps = { color: new K() };
         const p = make(T, { label: [1], key: \"x\" });
         const r = new R(p.color);
         const q = new Q(p.label);
         console.log(r.v, q.v);",
    );
    let r = field(tmpl(&pf, "R"), "v").kind.clone();
    assert!(!r.top, "{r:?}");
    assert!(
        r.objs.iter().any(|o| o.ends_with(":K")),
        "p.color lost K: {r:?}"
    );
    assert_eq!(
        r.objs.len(),
        1,
        "p.color took another key's value or a Number member: {r:?}"
    );
    assert_eq!(
        (r.funcs, r.builtin_objs),
        (0, 0),
        "p.color holds a Number's chain members: {r:?}"
    );
    let q = field(tmpl(&pf, "Q"), "v").kind.clone();
    assert!(
        !q.objs.iter().any(|o| o.ends_with(":K")),
        "p.label took color's value: {q:?}"
    );
}

/// FORIN-SAMEKEY-ENUM: the copy `np[p] = C[p]` in `for (p in C)` whose
/// subject is a re-assigned parameter (`C = C.defaultProps`, the narrowed
/// head copy, not ENUM1) reads only C's enumerable keys (ECMA-262 14.7.5.9):
/// a Number or Boolean subject yields no key, a String its index keys; the
/// built-in prototype members (`toFixed`, `constructor`, ...) are not
/// enumerable and never reach the copy, also under the unknown key that
/// `u`'s computed write leaves among the loop's keys.
#[test]
fn for_in_narrowed_subject_copy_reads_enumerable_keys() {
    let pf = facts(
        "class R { v: any; constructor(v: any) { this.v = v; } }
         class K { x = 1; }
         function resolve(C: any, base: any): any {
           var np: any = base, p: any;
           if ((C = C.defaultProps)) {
             np = {};
             for (p in C) void 0 === np[p] && (np[p] = C[p]);
           }
           return np;
         }
         function A() {}
         function B() {}
         function D() {}
         function E() {}
         (A as any).defaultProps = { color: new K() };
         (B as any).defaultProps = 5;
         (D as any).defaultProps = true;
         function U() {}
         (E as any).defaultProps = \"ab\";
         const u: any = {};
         u[String(Math.random())] = 2;
         (U as any).defaultProps = u;
         const xs = [resolve(A, {}), resolve(B, {}), resolve(D, {}), resolve(E, {}), resolve(U, {})];
         for (const x of xs) console.log(new R(x.color).v, new R(x[0]).v);",
    );
    let r = field(tmpl(&pf, "R"), "v").kind.clone();
    assert!(!r.top, "{r:?}");
    assert!(r.objs.iter().any(|o| o.ends_with(":K")), "lost K: {r:?}");
    assert_eq!(r.objs.len(), 1, "a copy took another value: {r:?}");
    assert_eq!(
        (r.funcs, r.builtin_objs),
        (0, 0),
        "a primitive subject copied its prototype members: {r:?}"
    );
}

/// Rule ENUM-ERROR: a for-in copy over an Error (a language one, one the
/// program gave `code`, one with a `cause`, the core error a failed
/// `JSON.parse` throws) reads only its enumerable keys: what the program
/// created on it (`code`) and the host keys of the core error, never the
/// non-enumerable `message`, `stack`, `cause`, nor a member of its
/// prototype chain (the Error constructors, `Error.prototype.toString`,
/// the `Object.prototype` methods), through the plain subject (ENUM1) and
/// the narrowed one (FORIN-SAMEKEY-ENUM) alike.
#[test]
fn for_in_error_subject_copy_reads_enumerable_keys() {
    let pf = facts(
        "class R { v: any; constructor(v: any) { this.v = v; } }
         class K { x = 1; }
         class C { y = 2; }
         function resolve(T: any, base: any): any {
           var np: any = base, p: any;
           if ((T = T.defaultProps)) {
             np = {};
             for (p in T) void 0 === np[p] && (np[p] = T[p]);
           }
           return np;
         }
         function copy(S: any): any { const d: any = {}; for (const k in S) d[k] = S[k]; return d; }
         const e1: any = new Error(\"m\");
         const e2: any = new TypeError(\"t\");
         e2.code = new K();
         const e3: any = new Error(\"c\", { cause: new C() });
         let e4: any = null;
         try { JSON.parse(String(Math.random())); } catch (e) { e4 = e; }
         function A() {}
         function B() {}
         (A as any).defaultProps = e2;
         (B as any).defaultProps = e4;
         const xs = [copy(e1), copy(e2), copy(e3), copy(e4), resolve(A, {}), resolve(B, {})];
         for (const x of xs) for (const k in x) console.log(new R(x[k]).v);",
    );
    let r = field(tmpl(&pf, "R"), "v").kind.clone();
    assert!(!r.top, "{r:?}");
    assert!(r.objs.iter().any(|o| o.ends_with(":K")), "lost K: {r:?}");
    assert_eq!(
        r.objs.len(),
        1,
        "a copy took a non-enumerable value (cause): {r:?}"
    );
    // The one builtin object is the core error's `requireStack` array
    // (R-CEOWN), an enumerable own key of a failed require's error in Node.
    assert_eq!(
        (r.funcs, r.builtin_objs),
        (0, 1),
        "an Error subject copied its chain's members: {r:?}"
    );
}

/// The rules on one for-in key are each their own (ECMA-262 13.15.2,
/// 20.1.2.4): each object has the key, with that key's value alone.
fn both_hold(body: &str, subject: &str) {
    let pf = facts(&format!(
        "class R {{ v: any; constructor(v: any) {{ this.v = v; }} }}
         class S {{ v: any; constructor(v: any) {{ this.v = v; }} }}
         class K {{ x = 1; }}
         class L {{ y = 1; }}
         function id(v: any): any {{ return v; }}
         const a: any = {{}};
         const b: any = {{}};
         function put(o: any) {{ for (const k in o) {{ {body} }} }}
         put({subject});
         console.log(new R(a.p).v, new S(b.p).v);"
    ));
    for class in ["R", "S"] {
        let k = field(tmpl(&pf, class), "v").kind.clone();
        assert!(
            k.top || k.objs.iter().any(|o| o.ends_with(":K")),
            "{body}: {class} lost the stored value: {k:?}"
        );
        assert!(
            k.top || !k.objs.iter().any(|o| o.ends_with(":L")),
            "{body}: {class} took another key's value: {k:?}"
        );
    }
}

const TWO_KEYS: &str = "{ p: new K(), q: new L() }";

#[test]
fn for_in_key_rules_expression() {
    both_hold("a[k] = b[k] = id(o[k]);", TWO_KEYS);
    both_hold("b[k] = a[k] = id(o[k]);", TWO_KEYS);
}

#[test]
fn for_in_key_rules_statements() {
    both_hold("const v = o[k]; a[k] = v; b[k] = v;", TWO_KEYS);
}

/// The same over a run shared by several key sets, each key a named store.
#[test]
fn for_in_key_rules_shared_run() {
    both_hold(
        "a[k] = b[k] = o[k];",
        "process.argv.length > 1 ? { p: new K() } : { p: new K(), r: 1 }",
    );
}

/// One getter defined under the loop's key on two objects (ECMA-262
/// 20.1.2.4): each object's own accessor gives the value.
#[test]
fn for_in_key_rules_accessor() {
    both_hold(
        "Object.defineProperty(a, k, { get }); Object.defineProperty(b, k, { get });",
        "{ p: 1 }); function get() { return new K(); } id(0",
    );
}

/// A data define, then an accessor define of the same key on one object
/// (ECMA-262 10.1.6.3 step 6): the later one is applied too.
#[test]
fn for_in_key_rules_define_order() {
    both_hold(
        "Object.defineProperty(a, k, { value: 1, configurable: true });
         Object.defineProperty(a, k, { get, configurable: true }); b[k] = get();",
        "{ p: 1 }); function get() { return new K(); } id(0",
    );
}
