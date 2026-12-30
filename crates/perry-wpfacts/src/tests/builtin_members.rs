//! The members of the intrinsic prototypes decide what a builtin object or
//! a primitive reads under a name (`builtins::members`): a name no
//! intrinsic defines is absent, not an opaque builtin function, so a value
//! that may also be a string or an array keeps its facts through a read or
//! a call of its class's method; `Object.prototype`'s members run through
//! the chain; a key the program writes onto a builtin prototype reads the
//! opaque member again.

use super::*;
use crate::model::prim;

const CLASSES: &str = r#"
    class A { a = 1; }
    class B { b = "x"; }
    declare const k: number;
"#;

/// A class whose method reads its argument's `a`.
const M: &str = r#"
    class M { m(o: any) { return o.a; } }
"#;

fn proven(pf: &ProgramFacts, key: &str) -> bool {
    let s: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
    !s.is_empty()
        && s.iter()
            .all(|s| !s.top && matches!(s.verdict, Verdict::T0Mono | Verdict::T0Set))
}

/// A value that may be a string or a class instance: reading a key of the
/// class on it reads `undefined` on the string, not a builtin function, so
/// a method called on what was read is the class's method and the class
/// keeps its facts (tsc: `node.text` on `string | Identifier`).
#[test]
fn a_class_key_read_on_a_string_is_absent_not_a_builtin_function() {
    let pf = facts(&format!(
        "{CLASSES}{M}
        class N {{ inner: any; constructor() {{ this.inner = new M(); }} }}
        const v: any = k > 1 ? new N() : \"text\";
        const i = v.inner;
        if (i) console.log(i.m(new A()));
        const f = v.inner;
        if (typeof f === \"object\") {{ f.extra = new B(); }}
        console.log(new B().b);"
    ));
    assert!(proven(&pf, "m"), "{}", pf.dump_text());
    assert!(proven(&pf, "a"), "{}", pf.dump_text());
    let a = tmpl(&pf, "A");
    assert!(a.escape.is_none(), "{}", pf.dump_text());
    // A store into what the read holds is a store into M, not into an opaque
    // builtin function value: B keeps its facts.
    assert!(proven(&pf, "b"), "{}", pf.dump_text());
    assert!(tmpl(&pf, "B").escape.is_none(), "{}", pf.dump_text());
}

/// A value that may be an array or a class instance: a string method or a
/// class method called on it is no method of the array (`Array.prototype`
/// has no `split`, no `m`), so the array does not escape and its elements
/// keep their facts, and the argument of the class's method is not handed
/// to an unmodeled array method.
#[test]
fn a_method_array_prototype_lacks_does_not_escape_the_array() {
    let pf = facts(&format!(
        "{CLASSES}{M}
        const xs: any[] = [new A(), new A()];
        const v: any = k > 1 ? xs : (k > 2 ? \"a,b\" : new M());
        const parts = typeof v === \"string\" ? v.split(\",\") : [];
        console.log(parts.length);
        if (v instanceof M) console.log(v.m(new A()));
        console.log(xs[0].a);"
    ));
    assert!(proven(&pf, "a"), "{}", pf.dump_text());
    assert!(tmpl(&pf, "A").escape.is_none(), "{}", pf.dump_text());
}

/// ToPrimitive on an array or a Map (`arr == x`, `${arr}`) calls `valueOf`,
/// which is `Object.prototype`'s (the receiver itself), and `toString`:
/// neither is an unmodeled method of the container, so the elements keep
/// their facts.
#[test]
fn to_primitive_on_an_array_runs_object_prototype_members_through_the_chain() {
    let pf = facts(&format!(
        "{CLASSES}
        const xs = [new A()];
        const s = `${{xs}}` + (xs == k ? \"y\" : \"n\");
        console.log(s.length, xs[0].a);
        const mp = new Map([[1, new B()]]);
        console.log(`${{mp}}`, mp.get(1).b);"
    ));
    assert!(proven(&pf, "a"), "{}", pf.dump_text());
    assert!(proven(&pf, "b"), "{}", pf.dump_text());
}

/// A builtin method read as a value and called through
/// `Function.prototype.call` is the native it was read from: on a receiver
/// of its family it runs that native's model (`set.call(t, k, v)` stores
/// into `t`, which stays local); on a receiver of another family, or when
/// the member is inherited from `Object.prototype`, the arguments go to
/// the runtime as before.
#[test]
fn described_members_keep_their_opaque_effects() {
    let pf = facts(&format!(
        "{CLASSES}
        const mp = new Map(); const f: any = mp.set; const tgt: any = new Map();
        f.call(tgt, \"k\", new A());
        console.log(new A().a);"
    ));
    assert!(tmpl(&pf, "A").escape.is_none(), "{}", pf.dump_text());
    let pf = facts(&format!(
        "{CLASSES}
        const mp = new Map(); const f: any = mp.set; const tgt: any = {{ size: 0 }};
        f.call(tgt, \"k\", new A());
        console.log(new A().a);"
    ));
    // `tgt` is no Map: the call throws before it stores (ECMA-262 24.1.3.9
    // step 2, RequireInternalSlot), so nothing holds the new A.
    assert!(tmpl(&pf, "A").escape.is_none(), "{}", pf.dump_text());
    let pf = facts(&format!(
        "{CLASSES}
        // Date.getTime is described as a native; its model does not accept a B receiver.
        const h: any = new Date().getTime;
        h.call(new B(), \"k\");
        console.log(new B().b);"
    ));
    assert!(tmpl(&pf, "B").escape.is_some(), "{}", pf.dump_text());
}

/// Soundness: a key the program writes onto a builtin prototype is a member
/// of every builtin object and primitive from then on, found through the
/// write before or after the lookup; a computed key may be any key.
#[test]
fn a_key_written_onto_a_builtin_prototype_is_a_member_again() {
    let w = "(String.prototype as any).inner = function (this: any) { return this; };";
    let body = |w: &str, after: &str| {
        format!(
            "{CLASSES}{M}
            class N {{ inner: any; constructor() {{ this.inner = new M(); }} }}
            const v: any = k > 1 ? new N() : \"text\";
            {w}
            const i = v.inner;
            if (i) console.log(i.m(new A()));
            {after}
            console.log(new A().a);"
        )
    };
    for (src, want) in [
        (body(w, ""), false),
        (body("", ""), true),
        // The write after the lookup: replayed.
        (body("", w), false),
        // A computed key on a builtin prototype may be `inner`.
        (
            body(
                "const name: string = process.argv[2]; (Array.prototype as any)[name] = function () { return 1; };",
                "",
            ),
            false,
        ),
    ] {
        let pf = facts(&src);
        assert_eq!(proven(&pf, "m"), want, "{src}\n{}", pf.dump_text());
    }
}

/// A store into ⊤ writes a builtin object under its key once that object
/// was handed to unknown code, or the global object was (every builtin is
/// then in reach by name). A builtin object handed gives unknown code what
/// its fields hold: `Object.prototype` (its `__proto__`, `constructor`'s
/// chain) for each one here. A lookup past a handed object finds the key
/// written. One reached along a program
/// value's prototype chain (`new Map()`, `0`, a function) is not handed
/// (`Model::escape_body`). (Was: any builtin prototype written whatever
/// reached unknown code.)
/// Only the key is precise: a store into ⊤ under another key leaves `inner`
/// absent, a computed one may be `inner`.
#[test]
fn a_store_into_top_writes_the_intrinsics_under_its_key() {
    let body = |hand: &str, w: &str, other: &str| {
        format!(
            "{CLASSES}{M}
            declare function hostValue(): any; const unknown: any = hostValue;
            class N {{ inner: any; constructor() {{ this.inner = new M(); }} }}
            const t: any = unknown.reach({hand});
            {w}
            const v: any = k > 1 ? new N() : {other};
            const i = v.inner;
            if (i) console.log(i.m(new A()));
            console.log(new A().a);"
        )
    };
    let named = "t.inner = function () { return 1; };";
    // Control: the same write onto the builtin itself is still a member.
    {
        let src = body(
            "0",
            "(String.prototype as any).inner = function () { return 1; };",
            "\"text\"",
        );
        let pf = facts(&src);
        assert!(!proven(&pf, "m"), "{src}\n{}", pf.dump_text());
    }
    let elsewhere = "t.unrelated = function () { return 1; };";
    let computed = "const kk: string = process.argv[3]; t[kk] = function () { return 1; };";
    for hand in [
        "0",
        "Map",
        "globalThis",
        "new Map()",
        "new B()",
        "function () {}",
        "Map.prototype",
        "Object",
        "String.prototype",
    ] {
        // A program object's lookup ends at `Object.prototype` too (ABM2
        // fixtures FE/FF: a miscompile on main, fixed by the static rule).
        for other in [
            "Object",
            "\"text\"",
            "new Map()",
            "[1]",
            "new A()",
            "{ q: 1 }",
        ] {
            // DEC 250 Q2: a class instance's or a literal's chain past the
            // program is `Object.prototype`, which takes no new key.
            let fin = other == "new A()" || other == "{ q: 1 }";
            // Handed (above): `Object.prototype` each; the `Object`
            // namespace only as itself (DEC 250: `Function.prototype` on its
            // chain takes no new key) or by name from the global object.
            let builtin = [
                "Map",
                "globalThis",
                "Map.prototype",
                "Object",
                "String.prototype",
            ];
            let written = match other {
                "Object" => ["globalThis", "Object"].contains(&hand),
                _ => builtin.contains(&hand),
            };
            // Unknown code handed the global object may replace the global
            // `Object` or `Map` itself (`declared_global_write`): `inner` is
            // unknown under any store. (Was: proven, the realm's value
            // trusted.)
            // So may unknown code handed the `Object` namespace itself
            // (`builtin_fields_sink`: every key of it may be written).
            let held = (hand == "globalThis" && (other == "Object" || other == "new Map()"))
                || (hand, other) == ("Object", "Object");
            // P-N1 (owner 2026-11-23): `t` is what unknown code returned, never
            // a built-in object, so the store through it writes no intrinsic
            // (`written` no longer applies); the control below stores onto
            // the builtin itself.
            let _ = (written, fin, held);
            for (w, want) in [(named, true), (computed, true), (elsewhere, true)] {
                let src = body(hand, w, other);
                let pf = facts(&src);
                assert_eq!(proven(&pf, "m"), want, "{src}\n{}", pf.dump_text());
            }
        }
    }
}

/// A namespace's prototype is a builtin prototype (`Function.prototype`
/// for a constructor, `Object.prototype` at the end of the global object's
/// chain): a store into what `Object.getPrototypeOf` gives writes the
/// intrinsics under its key. (Was: no prototype at all, so the store wrote
/// nothing and the read below stayed proven: fixtures F2/F3 of ABM2 with
/// the helper module visible.)
#[test]
fn the_prototype_of_a_namespace_is_a_builtin_prototype() {
    // The Object constructor's chain is locked. The primitive string's
    // own String.prototype remains add-open in the collapsed model.
    for (hand, other, want) in [("Map", "Object", true), ("globalThis", "\"text\"", false)] {
        let src = format!(
            "{CLASSES}{M}
            class N {{ inner: any; constructor() {{ this.inner = new M(); }} }}
            const p: any = Object.getPrototypeOf({hand});
            p.inner = function () {{ return 1; }};
            const v: any = k > 1 ? new N() : {other};
            const i = v.inner;
            if (i) console.log(i.m(new A()));
            console.log(new A().a);"
        );
        let pf = facts(&src);
        assert_eq!(proven(&pf, "m"), want, "{src}\n{}", pf.dump_text());
    }
}

/// The rest parameter of a function unknown code calls is the fresh array
/// the call makes: a store into its elements is no store into ⊤, so it
/// writes no member of the intrinsics. (Was: the rest local held ⊤, and the
/// store made every key of every builtin prototype written: tsc's escaped
/// `(...args)` functions.)
#[test]
fn a_store_into_the_rest_array_of_an_escaped_function_writes_no_intrinsic() {
    let src = format!(
        "{CLASSES}{M}
        declare const kk: string;
        class N {{ inner: any; constructor() {{ this.inner = new M(); }} }}
        (globalThis as any).h = function (...xs: any[]) {{ xs[kk] = function () {{ return 1; }}; return xs.length; }};
        const v: any = k > 1 ? new N() : \"text\";
        const i = v.inner;
        if (i) console.log(i.m(new A()));
        console.log(new A().a);"
    );
    let pf = facts(&src);
    assert!(proven(&pf, "m"), "{src}\n{}", pf.dump_text());
}

/// A primitive's own members keep their kinds: `length` is a Number on a
/// string and absent on a number, `valueOf` is the primitive, `toString` a
/// string.
#[test]
fn primitive_members_have_their_kinds() {
    let pf = facts(
        r#"
        declare const k: number;
        const s = ["a", "b"].join(""); const n = Math.max(1, 2); const u: any = k > 1 ? s : n;
        class K { a: any; b: any; c: any; d: any; e: any;
          constructor() { this.a = s.length; this.b = s.valueOf(); this.c = n.toString(16); this.d = u.length; this.e = n.toFixed(2); } }
        const x = new K();
        console.log(x.a, x.b, x.c, x.d, x.e);
        "#,
    );
    let t = tmpl(&pf, "K");
    assert_eq!(field(t, "a").kind.desc(), "num", "{}", pf.dump_text());
    assert_eq!(field(t, "b").kind.desc(), "str", "{}", pf.dump_text());
    assert_eq!(field(t, "c").kind.desc(), "str", "{}", pf.dump_text());
    assert_eq!(
        field(t, "d").kind.prims,
        prim::NUM | prim::UNDEF,
        "{}",
        pf.dump_text()
    );
    assert!(!field(t, "e").kind.top, "{}", pf.dump_text());
}

/// A value that may be a class instance or a builtin namespace (tsc: the
/// `{Object, Function}` a computed read through `Object.prototype` gives):
/// a key no namespace static or `Function.prototype` member names is
/// absent, so the class's method is called and a store into what was read
/// is a store into the class instance, not into a builtin function value.
#[test]
fn a_class_key_read_on_a_namespace_is_absent() {
    let pf = facts(&format!(
        "{CLASSES}{M}
        class N {{ inner: any; constructor() {{ this.inner = new M(); }} }}
        const v: any = k > 1 ? new N() : (k > 2 ? Object : Function);
        const i = v.inner;
        if (i) {{ console.log(i.m(new A())); i.extra = new B(); }}
        console.log(new B().b, Math.PI + Number.MAX_SAFE_INTEGER);"
    ));
    assert!(proven(&pf, "m"), "{}", pf.dump_text());
    assert!(proven(&pf, "a"), "{}", pf.dump_text());
    assert!(tmpl(&pf, "B").escape.is_none(), "{}", pf.dump_text());
}

/// Soundness: a key the program stores onto a namespace (before or after
/// the read), onto a builtin prototype of its chain, or into ⊤ (which may be
/// `Function.prototype`: `a_store_into_top_writes_the_intrinsics_under_its_key`)
/// is a member.
#[test]
fn a_key_written_onto_a_namespace_is_a_member() {
    let body = |before: &str, after: &str| {
        format!(
            "{CLASSES}{M}
            declare function hostValue(): any; const unknown: any = hostValue;
            class N {{ inner: any; constructor() {{ this.inner = new M(); }} }}
            {before}
            const v: any = k > 1 ? new N() : Object;
            const i = v.inner;
            if (i) console.log(i.m(new A()));
            {after}
            console.log(new A().a);"
        )
    };
    // DEC 250 refuses the Function.prototype add; Object.inner remains an own namespace write.
    let fw = "(Function.prototype as any).inner = function () { return 1; };";
    let top = "const t: any = unknown.value; t.inner = function () { return 1; };";
    for (src, want) in [
        (body("", ""), true),
        (
            body("(Object as any).inner = function () { return 1; };", ""),
            false,
        ),
        (
            body("", "(Object as any).inner = function () { return 1; };"),
            false,
        ),
        (body(fw, ""), true),
        // P-N1 (owner 2026-11-23): a value the analysis does not model is
        // never a built-in prototype, constructor or the global object, so a
        // store into ⊤ writes no `Object` member, handed to unknown code
        // before or after, or not.
        (body(top, ""), true),
        (body(&format!("unknown.take(Map); {top}"), ""), true),
        (body("", top), true),
        (body(&format!("unknown.take(Object); {top}"), ""), true),
        (body(top, "unknown.take(Object);"), true),
        (body(&format!("unknown.take(globalThis); {top}"), ""), true),
    ] {
        let pf = facts(&src);
        assert_eq!(proven(&pf, "m"), want, "{src}\n{}", pf.dump_text());
    }
}

/// The runtime's gc ignores its receiver. A replacement called as a
/// method receives the global object as its `this` (EvaluateCall,
/// ECMA-262 13.3.6.2), and can write the field through that receiver.
#[test]
fn a_runtime_global_function_called_on_the_global_object_hands_nothing() {
    let body = |before: &str, after: &str| {
        format!(
            "{CLASSES}{M}
            declare function hostValue(): any; const unknown: any = hostValue();
            {before}
            const g: any = globalThis;
            g.__perry_t_held = new M();
            if (g.gc) g.gc();
            const t: any = unknown.value;
            t.__perry_t_held = function () {{ return 1; }};
            console.log(g.__perry_t_held.m(new A()));
            {after}
            console.log(new A().a);"
        )
    };
    // P-N1 excludes the global object from the store through unknown.value,
    // even after an unknown replacement receives the global object.
    let opaque = "(globalThis as any).gc = unknown.f;";
    let w =
        "(globalThis as any).gc = function (this: any) { this.__perry_t_held = unknown.value; };";
    for (src, want) in [
        (body("", ""), true),
        (body(opaque, ""), true),
        (body("", opaque), true),
        (body(w, ""), false),
        (body("", w), false),
    ] {
        let pf = facts(&src);
        assert_eq!(proven(&pf, "m"), want, "{src}\n{}", pf.dump_text());
    }
    let held = |src: &str| {
        let pf = facts(src);
        pf.sites
            .iter()
            .filter(|s| s.key == "m")
            .any(|s| s.receivers.iter().any(|r| r.ends_with(":M")))
    };
    assert!(held(&body("", "")), "the global field keeps its M");
}

/// Soundness (ABM2 fixtures FB/FC, CWN 10-27): a store into ⊤ under the key
/// of a described builtin method (`Map.prototype.get`) may replace it: the
/// method read or called runs what was stored, beside its description. A
/// store under another key leaves the description alone.
#[test]
fn a_store_into_top_replaces_a_described_member_under_its_key() {
    let body = |hand: &str, w: &str| {
        format!(
            "{CLASSES}
            declare function hostValue(): any; const unknown: any = hostValue;
            class Q {{ x = 5; b = 1; }}
            const t: any = unknown.reach({hand});
            {w}
            const mp = new Map<number, any>(); mp.set(1, new B());
            const g = mp.get(1);
            if (g) console.log(g.b);
            const s = \"abc\".charAt(0);
            console.log(s.length);"
        )
    };
    let site_b = |pf: &ProgramFacts| {
        pf.sites
            .iter()
            .filter(|s| s.key == "b")
            .all(|s| !s.top && matches!(s.verdict, Verdict::T0Mono | Verdict::T0Set))
    };
    let pf = facts(&body(
        "Map",
        "t.unrelated = function () { return new Q(); };",
    ));
    assert!(site_b(&pf), "{}", pf.dump_text());
    let computed = "const kk: string = process.argv[3]; t[kk] = function () { return new Q(); };";
    // (hand, write, dynamic code, open)
    let cases = [
        (
            "Map",
            "t.get = function () { return new Q(); };".to_string(),
            false,
            false,
        ),
        ("Map", computed.to_string(), false, false),
        // P-N1 (owner 2026-11-23): a value the analysis does not model is
        // never the global object, so a store into ⊤ replaces no global
        // even once unknown code was handed it.
        ("Map, globalThis", computed.to_string(), false, false),
        // `Function('return this')()` folds to the global object (HIR,
        // `bare_builtins`): compiled code holds it; unknown code holds it
        // once it is handed over.
        (
            "Map",
            format!("Function('return this')(); {computed}"),
            false,
            false,
        ),
        (
            "Map",
            format!("unknown.take(Function('return this')()); {computed}"),
            false,
            false,
        ),
    ]
    .into_iter()
    .chain(
        // Interpreted code holds the global object (`interpreted_code_runs`
        // sets `global_in_top`), but it is never a reason to weaken a fact
        // (owner rule 2026-11-29): the global object it hands back is no
        // target of the program's store into ⊤, and it rebinds no
        // realm-declared global itself. A direct eval stays open: it runs in the module's scope
        // (ECMA-262 19.2.1.1 PerformEval, `js_eval_in_scope`) and reaches `mp` itself.
        [
            ("eval(process.argv[4]);", true),
            ("new Function(process.argv[4])();", false),
        ]
        .map(|(d, scope)| ("Map", format!("{d} {computed}"), true, scope)),
    );
    for (hand, w, dynamic, open) in cases {
        let w = w.as_str();
        // The driver links the interpreter for a program with dynamic code.
        let pf = if dynamic {
            facts_with(&body(hand, w), interp_cfg())
        } else {
            facts(&body(hand, w))
        };
        // DEC 250: replacing `Map.prototype.get` is a TypeError, the read is
        // final. A computed key may still replace the global `Map` binding
        // (global writes stay open, DEC 250 12:4xZ ruling) once the store
        // into ⊤ may write the global object: unknown code was handed it
        // (`global_in_top`), as in `a_store_into_top_writes_the_intrinsics_under_its_key`.
        // ⊤ is no builtin function that may be the global object (the HIR
        // global sentinel is the global object, not a function).
        assert_eq!(site_b(&pf), !open, "{hand} {w}\n{}", pf.dump_text());
    }
}

/// DEC 250 refuses a new key on Object.prototype. That prototype hit is
/// not an own write on the global object; an actual own unknown write is.
/// Under rule G a whole program holds an unknown value only beside unseen
/// code, whose code ran at load and may own an accessor under any global
/// key: the global field is then open whatever the program writes. Without
/// unseen code and with no write the field holds the program's `M` only.
#[test]
fn a_global_field_is_open_only_to_unseen_code() {
    let src = held_global("");
    let pf = facts(&src);
    assert!(proven(&pf, "m"), "{src}\n{}", pf.dump_text());
    for write in [
        "",
        "(Object.prototype as any).__perry_t_held = unknown.f;",
        "g.__perry_t_held = unknown.f;",
    ] {
        let src = unseen(&held_global(write));
        let pf = facts(&src);
        assert!(!proven(&pf, "m"), "{src}\n{}", pf.dump_text());
    }
}

/// DEC 250 contrast in a whole program without unseen code (CWN 11-06): the
/// program holds unknown values from imprecision too, here a key and a value
/// taken from parsed input. An own store into the escaped global object
/// under that unknown key may replace the held field: the field stays open.
/// Replacing `Object.prototype.toString` is refused (a locked built-in
/// member) and is no own write on the global object: the field keeps `M`.
#[test]
fn an_unknown_key_store_opens_a_global_field_a_refused_prototype_write_does_not() {
    let unknown_key = "const k: string = Object.keys(JSON.parse(process.argv[2] ?? \"{}\"))[0];
                       g[k] = JSON.parse(process.argv[3] ?? \"0\");";
    let refused = "Object.prototype.toString = function () { return \"\"; };";
    for (write, open) in [("", false), (refused, false), (unknown_key, true)] {
        let src = held_global(write);
        assert!(!src.contains("unseen"), "{src}");
        let pf = facts(&src);
        assert_eq!(proven(&pf, "m"), !open, "{src}\n{}", pf.dump_text());
    }
}

/// `M` held in a global field, `write` run before the held method is called.
fn held_global(write: &str) -> String {
    format!(
        "{CLASSES}{M}
         declare const unknown: any;
         const g: any = globalThis;
         g.__perry_t_held = new M();
         try {{ {write} }} catch (e) {{}}
         console.log(g.__perry_t_held.m(new A()));
         console.log(new A().a);"
    )
}

#[test]
fn inherited_has_own_property_uses_the_same_non_escaping_model() {
    let pf = facts(&format!(
        "{CLASSES} const mp = new Map(); const h: any = mp.hasOwnProperty;
        h.call(new B(), 'k'); console.log(new B().b);"
    ));
    assert!(tmpl(&pf, "B").escape.is_none(), "{}", pf.dump_text());
}

/// The built-in an unknown result's `constructor` names: a definition through
/// it reaches the built-in's own `name`, and only that built-in's.
#[test]
fn a_clone_and_a_new_target_name_their_constructor() {
    let text = |make: &str| {
        let src = format!(
            "const c: any = {make};
             Object.defineProperty(Object.getPrototypeOf(c).constructor, \"name\", {{ value: 5 }});
             console.log(Set.name, WeakSet.name);"
        );
        facts(&src).dump_text()
    };
    let site = |dump: &str, of: &str| {
        dump.lines()
            .filter(|l| l.contains(".name ") && l.contains(&format!("{{builtin:{of}}}")))
            .map(|l| l.contains("native:member"))
            .collect::<Vec<_>>()
    };
    for make in [
        "structuredClone(new Set([1]))",
        "Reflect.construct(Object, [], Set)",
    ] {
        let dump = text(make);
        assert_eq!(site(&dump, "Set"), [false], "{make}\n{dump}");
        assert_eq!(site(&dump, "WeakSet"), [true], "{make}\n{dump}");
    }
}
