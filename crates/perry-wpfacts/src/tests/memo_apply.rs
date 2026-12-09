//! MEMOAPPLY: a memoize decorator (xterm `@memoize`, through the TS
//! `__decorate` helper) reads a method with
//! `Object.getOwnPropertyDescriptor(C, key).value` and calls it back with
//! `Function.prototype.apply`. Its wrapper caches the result with
//! `Object.defineProperty(this, s2, { value })` under `` s2 = `$memoize$${key}` ``
//! and reads it back as `this[s2]`.
use super::*;

fn stops(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

#[test]
fn memoized_static_method_stays_known() {
    let s = stops(include_str!("memo_apply_static.ts"));
    assert!(s.is_empty(), "{}", s.join("\n"));
}

#[test]
fn memoized_static_method_through_a_shared_decorate_helper_stays_known() {
    let s = stops(include_str!("memo_apply_shared.ts"));
    assert!(s.is_empty(), "{}", s.join("\n"));
}

/// `Object.defineProperty(o, k, desc)` on receiver `recv` under key `key`
/// (built in `def(x)` from its argument), then `read` called with `apply`.
/// `Function` is the defined value: a call of it through `apply` is
/// dynamic code, the STOP.
fn define_then(recv_decl: &str, recv: &str, key: &str, read: &str, value_call: bool) -> String {
    let define = match value_call {
        // A call of `Object.defineProperty` as a value (the dynamic call
        // lowering keeps): `Cons::DefineAnyKey` with `desc`.
        true => {
            "const dp = Object.defineProperty; dp(o, s, { configurable: true, value: Function });"
        }
        false => "Object.defineProperty(o, s, { configurable: true, value: Function });",
    };
    format!(
        "{recv_decl}\n\
         function def(o: any, x: string) {{ const s = {key}; {define} }}\n\
         def({recv}, String(process.argv[2]));\n\
         const f = ({recv} as any){read};\n\
         if (typeof f === \"function\") console.log(f.apply({recv}, [\"return 1\"]));\n"
    )
}

const CLASS: &str = "class K { static m() { return 1; } }";
const LIT: &str = "const L: any = { m() { return 1; } };";

/// Rule DEF-SHAPE: a define under a key of known shape (`$p$` + a String)
/// creates or replaces one own property whose name that shape spells
/// (ECMA-262 20.1.2.4 -> 7.3.8 -> 10.1.6.3; 7.1.19: a String key is
/// itself). A named read of a key the shape cannot spell (`value`) never
/// sees the defined value.
#[test]
fn a_define_under_a_shaped_key_never_reaches_a_named_read_outside_the_shape() {
    for (decl, recv) in [(CLASS, "K"), (LIT, "L")] {
        for value_call in [false, true] {
            let src = define_then(decl, recv, "`$p$${x}`", ".value", value_call);
            let s = stops(&src);
            assert!(
                s.is_empty(),
                "{recv} value_call={value_call}\n{src}\n{}",
                s.join("\n")
            );
        }
    }
}

/// The shaped define stays visible where its shape may name the key: a
/// read under a key of the same shape, and a read under any key.
#[test]
fn a_define_under_a_shaped_key_reaches_reads_its_shape_meets() {
    for (decl, recv) in [(CLASS, "K"), (LIT, "L")] {
        for value_call in [false, true] {
            for read in [
                "[`$p$${String(process.argv[2])}`]",
                "[String(process.argv[2])]",
                "[\"$p$1\"]",
            ] {
                let src = define_then(decl, recv, "`$p$${x}`", read, value_call);
                let s = stops(&src);
                assert!(
                    !s.is_empty(),
                    "{recv} {read} value_call={value_call}: no STOP\n{src}"
                );
            }
        }
    }
}

/// A key of no known shape defines under any key, a named read among them.
#[test]
fn a_define_under_an_unknown_key_reaches_a_named_read() {
    for (decl, recv) in [(CLASS, "K"), (LIT, "L")] {
        let src = define_then(decl, recv, "x", ".value", false);
        assert!(!stops(&src).is_empty(), "{recv}: no STOP\n{src}");
    }
}

fn facts(src: &str) -> ProgramFacts {
    let module = perry_parser::parse_typescript(src, "m.ts").expect("parses");
    let hir = super::foreign_code(perry_hir::lower_module(&module, "m", "m.ts").expect("lowers"));
    crate::compute(&[("m.ts".to_string(), &hir)], &FactsConfig::default())
}

fn proven(pf: &ProgramFacts, key: &str) -> bool {
    let s: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
    assert!(!s.is_empty(), "no site .{key}");
    s.iter()
        .all(|s| matches!(s.verdict, Verdict::T0Mono | Verdict::T0Set))
}

/// `h` defined on `recv` under `` `$p$${x}` ``, then `recv<read>` stored
/// where an unseen module reads it: `h.m` is proven exactly when the read
/// cannot see the define.
fn leak_program(recv_decl: &str, recv: &str, read: &str) -> String {
    unseen(&format!(
        "class H {{ m = 3; }}\n\
         const h = new H();\n\
         {recv_decl}\n\
         function def(o: any, x: string) {{ const s = `$p$${{x}}`; Object.defineProperty(o, s, {{ configurable: true, value: h }}); }}\n\
         def({recv}, String(process.argv[2]));\n\
         (globalThis as any).g = ({recv} as any){read};\n\
         console.log(h.m);\n"
    ))
}

/// DEF-SHAPE with CLASS-SHAPE: the shaped define is seen by a read under
/// any key (a class constructor's unknown-key read included) and under a
/// key of a meeting shape, and not by a named read the shape cannot spell.
#[test]
fn a_shaped_define_leaks_through_the_reads_that_may_name_it_only() {
    for (decl, recv) in [(CLASS, "K"), (LIT, "L")] {
        for read in [
            "[String(process.argv[2])]",
            "[`$p$${String(process.argv[2])}`]",
            "[\"$p$1\"]",
        ] {
            let src = leak_program(decl, recv, read);
            assert!(
                !proven(&facts(&src), "m"),
                "{recv}{read}: h.m proven\n{src}"
            );
        }
        let src = leak_program(decl, recv, ".value");
        assert!(
            proven(&facts(&src), "m"),
            "{recv}.value: h.m not proven\n{src}"
        );
    }
}

/// The `__decorate` helper also calls the decorator with one argument (a
/// class decorator, `o3(r)`), so the wrapper's `i6` may be `undefined` and
/// `` `$memoize$${i6}` `` may be "$memoize$undefined" (rule PLUS-NAMED).
/// The memo is the instance `h`; an unseen module reads `K.other`, which
/// the memo never names, so `h.m` stays proven.
#[test]
fn memoized_static_method_of_a_decorator_also_called_on_a_class_stays_known() {
    let src = unseen(include_str!("memo_apply_class_too.ts"));
    assert!(proven(&facts(&src), "m"), "h.m not proven");
    for key in ["$memoize$isTouchDevice", "$memoize$undefined"] {
        let src = src.replace("(K as any).other", &format!("(K as any)[\"{key}\"]"));
        assert!(!proven(&facts(&src), "m"), "{key}: h.m proven");
    }
}

/// `Object.defineProperty(K, `$p$${x}`, { value: Function })` with `x` each
/// of `vals`, then `K<read>` called with `apply`.
fn define_parts(vals: &[&str], read: &str) -> String {
    let calls: String = vals.iter().map(|v| format!("def(K, {v});\n")).collect();
    format!(
        "{CLASS}\n\
         function def(o: any, x: any) {{ const s = `$p$${{x}}`; Object.defineProperty(o, s, {{ configurable: true, value: Function }}); }}\n\
         {calls}\
         const f = (K as any){read};\n\
         if (typeof f === \"function\") console.log(f.apply(K, [\"return 1\"]));\n"
    )
}

/// Rule PLUS-NAMED (ECMA-262 13.15.3, 7.1.17): in a String concatenation
/// `undefined`, `null` and the booleans are their texts, so the key is
/// one of the constants and a read of another name never sees the define.
/// A Number part stays open (`$p$1` may be the key); a Symbol part throws.
#[test]
fn named_primitive_parts_of_a_concatenation_are_their_texts() {
    let named = ["\"a\"", "undefined", "null", "true", "false"];
    for read in [".value", "[\"$p$1\"]", "[\"$p$b\"]", "[\"$p$\u{e9}a\"]"] {
        let src = define_parts(&named, read);
        let s = stops(&src);
        assert!(s.is_empty(), "{read}\n{src}\n{}", s.join("\n"));
    }
    for read in [
        "[\"$p$undefined\"]",
        "[\"$p$null\"]",
        "[\"$p$true\"]",
        "[\"$p$false\"]",
        "[\"$p$a\"]",
    ] {
        let src = define_parts(&named, read);
        assert!(!stops(&src).is_empty(), "{read}: no STOP\n{src}");
    }
    let src = define_parts(&["\"a\"", "Symbol()"], "[\"$p$b\"]");
    let s = stops(&src);
    assert!(s.is_empty(), "symbol\n{src}\n{}", s.join("\n"));
    let src = define_parts(&["\"a\"", "undefined", "Date.now()"], "[\"$p$1\"]");
    assert!(!stops(&src).is_empty(), "number part: no STOP\n{src}");
}

/// `Object.defineProperty(K, k, { value: Function })` with `k` one of two
/// String constants, then `K<read>` called with `apply`.
fn define_consts(read: &str) -> String {
    format!(
        "{CLASS}\n\
         Object.defineProperty(K, Math.random() > 1 ? \"$p$a\" : \"$p$b\", {{ configurable: true, value: Function }});\n\
         const f = (K as any){read};\n\
         if (typeof f === \"function\") console.log(f.apply(K, [\"return 1\"]));\n"
    )
}

/// Rule DEFKEY-CLASS: a define on a class constructor under a key of
/// String constants defines each constant by name (a function object's
/// [[DefineOwnProperty]] is the ordinary one, ECMA-262 10.2, 10.1.6.3), so
/// a named read of another key never sees the defined value.
#[test]
fn a_define_on_a_class_under_string_constants_defines_those_names() {
    let s = stops(&define_consts(".value"));
    assert!(s.is_empty(), "{}", s.join("\n"));
    for read in ["[\"$p$a\"]", "[\"$p$b\"]", "[String(process.argv[2])]"] {
        assert!(!stops(&define_consts(read)).is_empty(), "{read}: no STOP");
    }
}
