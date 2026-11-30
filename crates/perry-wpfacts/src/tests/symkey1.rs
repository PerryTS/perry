//! SYMKEY1: a store under a `Symbol.for` key on the global object writes no
//! String-named global. `Symbol.for(s)` is the one registry symbol for `s`
//! (ECMA-262 20.4.2.2); a store under a Symbol key makes or replaces only
//! that symbol-keyed own property (10.1.9 OrdinarySet); a global binding
//! read looks up a String name (9.1.1.2 object environment record
//! HasBinding / GetBindingValue) and never sees it. Next's fetch patch does
//! `let rf = Symbol.for("next-patch"); ... globalThis[rf] = !0`: the key is a
//! `let` nothing reassigns (rule LET-ONCE), the key shape `Symbol.for`'s
//! (`KeyShape::symbol_for`), the store G2's (no native write).
use super::*;

/// What `x` holds after `body`, stored into the program object `holder.xv`.
/// (`top`, builtin objects, program objects, description)
fn xv(body: &str) -> (bool, usize, Vec<String>, String) {
    let src = format!(
        r#"
        class V {{ w = 1; }}
        const holder: any = {{ xv: 0 }};
        {body}
        holder.xv = x;
        console.log(holder.xv);
        "#
    );
    let pf = facts(&src);
    let fs: Vec<_> = pf
        .templates
        .iter()
        .flat_map(|t| &t.fields)
        .filter(|f| f.key == "xv")
        .collect();
    assert_eq!(fs.len(), 1, "one field xv");
    let k = &fs[0].kind;
    (k.top, k.builtin_objs, k.objs.clone(), k.desc())
}

const STORE: &str = "(globalThis as any)[k] = true;";

/// RED: the global `Map` after a store under `Symbol.for("p")` held by a
/// `let` is the builtin `Map` only.
#[test]
fn symkey1_symbol_for_let_store_keeps_global_reads() {
    for read in ["(globalThis as any).Map", "Map"] {
        let k = xv(&format!(
            "let k = Symbol.for(\"p\"); {STORE} const x: any = {read};"
        ));
        assert!(!k.0 && k.1 > 0, "{read}: {}", k.3);
    }
}

/// RED: the same store written in a function body, as Next's patch is
/// (`let rp = ..., rf = Symbol.for("next-patch")`, read then stored).
#[test]
fn symkey1_symbol_for_in_a_function_keeps_global_reads() {
    let k = xv(
        "function patch() { let rp = new Set([1]), rf = Symbol.for(\"next-patch\");\n\
         if ((globalThis as any)[rf]) return rp; (globalThis as any)[rf] = !0; return rp; }\n\
         patch(); const x: any = Map;",
    );
    assert!(!k.0 && k.1 > 0, "{}", k.3);
}

/// RED: the key written in place, and through a `const`.
#[test]
fn symkey1_symbol_for_literal_and_const_keep_global_reads() {
    for body in [
        "(globalThis as any)[Symbol.for(\"p\")] = true; const x: any = Map;",
        "const k = Symbol.for(\"p\"); (globalThis as any)[k] = true; const x: any = Map;",
    ] {
        let k = xv(body);
        assert!(!k.0 && k.1 > 0, "{body}: {}", k.3);
    }
}

/// KEEP: a reassigned `let` key, a `var` key (read before its initializer
/// it is `undefined`) and `Symbol.for` of an unknown String stay any key.
#[test]
fn symkey1_controls_stay_any_key() {
    for decl in [
        "let k: any = Symbol.for(\"p\"); if (process.argv[2] === \"a\") k = process.argv[3];",
        "var k: any = Symbol.for(\"p\");",
        "let k = Symbol.for(String(process.argv[2]));",
    ] {
        let k = xv(&format!("{decl} {STORE} const x: any = Map;"));
        assert!(k.0, "{decl}: {}", k.3);
    }
}

/// KEEP: a computed String key the global binding's name matches still
/// writes it: `"Ma" + s` may be `Map`.
#[test]
fn symkey1_string_key_still_writes_the_name() {
    let k = xv(
        "const s: any = process.argv[2]; (globalThis as any)[\"Ma\" + s] = new V();\n\
         const x: any = Map;",
    );
    assert!(k.2.iter().any(|o| o.contains('V')), "{}", k.3);
}
