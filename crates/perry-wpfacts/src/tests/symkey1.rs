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
    xv_with(body, facts)
}

/// `xv` lowered as the compiler lowers with facts on (the patched-builtins
/// scan, every direct namespace call as the pair `NamespacePatched(ns) ?
/// <generic> : <intrinsic>`), and whether the HIR holds a `Symbol` pair.
fn xv_pairs(body: &str) -> ((bool, usize, Vec<String>, String), bool) {
    let mut pair = false;
    let k = xv_with(body, |src| {
        let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
        let mut set = perry_hir::PatchedBuiltins::new();
        perry_hir::scan_patched_builtins(&module, &mut set);
        set.namespace_pairs = true;
        perry_hir::set_patched_builtins(std::sync::Arc::new(set));
        let hir = perry_hir::lower_module(&module, "t", "t.ts");
        perry_hir::clear_patched_builtins();
        let hir = foreign_code(hir.expect("lowers"));
        pair = format!("{hir:?}").contains("NamespacePatched(\"Symbol\")");
        let mut cfg = FactsConfig::default();
        cfg.max_work.get_or_insert(50_000_000);
        cfg.namespace_pairs = true;
        compute(&[("t.ts".to_string(), &hir)], &cfg)
    });
    (k, pair)
}

fn xv_with(
    body: &str,
    mut facts: impl FnMut(&str) -> ProgramFacts,
) -> (bool, usize, Vec<String>, String) {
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

/// RED: the `let` in a closure (an arrow inside an arrow) and the store in a
/// function declared there, as Next's bundle has it: one declaration,
/// however many closures enclose it.
#[test]
fn symkey1_symbol_for_let_in_a_closure_keeps_global_reads() {
    let k = xv(
        "(() => { (() => { let rp = new Set([1]), rf = Symbol.for(\"next-patch\");\n\
         function ry() { if ((globalThis as any)[rf]) return rp;\n\
         const n = function () { (globalThis as any)[rf] = !0; }; n(); return rp; }\n\
         ry(); })(); })(); const x: any = Map;",
    );
    assert!(!k.0 && k.1 > 0, "{}", k.3);
}

/// KEEP: the same closure `let`, reassigned to a String, may spell `Map`:
/// the read of `Map` takes the stored `true` (G2), and no unknown value.
#[test]
fn symkey1_reassigned_let_in_a_closure_stays_any_key() {
    let k = xv(
        "(() => { let k: any = Symbol.for(\"p\");\n\
         if (process.argv[2] === \"a\") k = process.argv[3];\n\
         (() => { (globalThis as any)[k] = true; })(); })(); const x: any = Map;",
    );
    assert!(!k.0 && k.3.contains("true"), "{}", k.3);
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

/// KEEP: a reassigned `let` key stays a String key that may spell `Map`:
/// the `Map` read holds `true` beside the realm's constructor (node:
/// `t.js a Map` prints `true`, no argument the constructor). ORDERFIX3: the
/// Symbol and the any String store kind by kind, so not ⊤ (it was ⊤ only
/// when both kinds reached the store in one delta). A `var` key (read before its initializer it is `undefined`, a
/// non-writable global) and `Symbol.for` of an unknown String (a Symbol,
/// EXPTOP1 rules SYMKEY-VAL, KEY-SYM) write no String binding: `Map` is the
/// realm's.
#[test]
fn symkey1_controls_stay_any_key() {
    let k = xv(&format!(
        "let k: any = Symbol.for(\"p\"); if (process.argv[2] === \"a\") k = process.argv[3]; {STORE} const x: any = Map;"
    ));
    assert!(!k.0 && k.3.contains("true"), "reassigned let: {}", k.3);
    for decl in [
        "var k: any = Symbol.for(\"p\");",
        "let k = Symbol.for(String(process.argv[2]));",
    ] {
        let k = xv(&format!("{decl} {STORE} const x: any = Map;"));
        assert!(!k.0 && k.1 > 0, "{decl}: {}", k.3);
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

/// Next's bundle as the facts lowering has it: `rf` is a `let` in a closure
/// initialized with the pair `NamespacePatched(Symbol) ?
/// globalThis.Symbol.for("next-patch") : Symbol.for("next-patch")`.
const NEXT_PATCH: &str = "(() => { (() => { let rp = new Set([1]), rf = Symbol.for(\"next-patch\");\n\
     function ry() { if ((globalThis as any)[rf]) return rp;\n\
     const n = function () { (globalThis as any)[rf] = !0; }; n(); return rp; }\n\
     ry(); })(); })();";

/// RED (SF-PAIR): while nothing replaces `Symbol` or `Symbol.for`, the
/// pair's generic arm returns nothing: the key is the registry symbol and the
/// store writes no String-named global.
#[test]
fn symkey1_symbol_for_pair_keeps_global_reads() {
    let (k, pair) = xv_pairs(&format!("{NEXT_PATCH} const x: any = Map;"));
    assert!(pair, "the fixture lowers Symbol.for as the namespace pair");
    assert!(!k.0 && k.1 > 0, "{}", k.3);
}

/// KEEP (SF-PAIR): `Symbol.for` replaced through a parameter the scan does
/// not see (the pair stays): the generic arm returns the replacement's
/// String, and the store under it may write any global: the stored `!0`
/// reaches the global `Map` read.
#[test]
fn symkey1_symbol_for_pair_replaced_member_stays_any_key() {
    let (k, pair) = xv_pairs(&format!(
        "function patch(o: any) {{ o.for = (s: string) => process.argv[2]; }} patch(Symbol);\n\
         {NEXT_PATCH} const x: any = Map;"
    ));
    assert!(pair, "the fixture lowers Symbol.for as the namespace pair");
    assert!(k.0 || k.3.contains("bool"), "{}", k.3);
}

/// KEEP (SF-PAIR): the program replaces `globalThis.Symbol`: the key is what
/// the replacement's `for` returns, any key: the stored `!0` reaches the
/// global `Map` read. (The original `Symbol.for` the read also holds gives
/// its registry Symbol, rule SYMFOR-CALL, no longer ⊤.)
#[test]
fn symkey1_symbol_replaced_stays_any_key() {
    let (k, _) = xv_pairs(&format!(
        "(globalThis as any).Symbol = {{ for: (s: string) => process.argv[2] }};\n\
         {NEXT_PATCH} const x: any = Map;"
    ));
    assert!(k.0 || k.3.contains("bool"), "{}", k.3);
}
