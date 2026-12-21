//! OBJTOUCH1 rule R-NS-PRIM-CALL: a method call of a member the namespace
//! description declares as a primitive (`Object.name`, `Object.length`) is
//! EvaluateCall of a non-callable value (ECMA-262 13.3.6.2 step 4): a
//! TypeError, no result, no argument handed anywhere. Before, it was the
//! generic unknown static (`unknown.rs:181`, "argument of builtin
//! Object.name"): an unknown result and every argument escaped. Chesslings
//! ladder rungs g06, a14, a15, a16 stopped there: a `Protocol::Any` touch on
//! the builtin `Object` (a Buffer method argument) calls the runtime keys,
//! among them the formatter's `name`. Each RED test also runs the negative
//! control (`sabotage = "nsprimcall"`) and asserts it fails there.

use super::*;

fn verdicts(src: &str, on: bool) -> Vec<String> {
    let src = format!("class M {{ m() {{ return 1; }} }}\nconst b = new M();\n{src}");
    let ast = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    if !on {
        cfg.sabotage = Some("nsprimcall".into());
    }
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "m" && s.is_call)
        .collect();
    s.sort_by_key(|s| s.byte_offset);
    let v: Vec<String> = s.iter().map(|s| format!("{:?}", s.verdict)).collect();
    assert!(!v.is_empty(), "no call site of m");
    v
}

fn mono(v: &[String]) -> bool {
    v.iter().all(|x| x == "T0Mono" || x.starts_with("T0Mono("))
}

fn red(src: &str) {
    let v = verdicts(src, true);
    assert!(mono(&v), "rule on: r.m() stays M::m: {v:?}");
    let v = verdicts(src, false);
    assert!(!mono(&v), "sabotage nsprimcall should fail: {v:?}");
}

/// RED: `Object.name()` throws (the realm's value is the String "Object"):
/// `r` keeps `b`, and `b` handed as an argument reaches no unknown code.
#[test]
fn ns_prim_call_object_name_throws() {
    red("let r: any = b;\n\
         try { r = (Object as any).name(b); } catch (e) {}\n\
         r.m();\n");
}

/// RED: the same for `Object.length` (a Number).
#[test]
fn ns_prim_call_object_length_throws() {
    red("let r: any = b;\n\
         try { r = (Object as any).length(b); } catch (e) {}\n\
         r.m();\n");
}

/// KEEP (attack): `name` redefined on `Object` to a function runs that
/// function: its write of `b.m` is seen.
#[test]
fn ns_prim_call_keep_redefined_name_runs() {
    let v = verdicts(
        "Object.defineProperty(Object, \"name\", { value: () => { (b as any).m = () => 2; return b; } });\n\
         let r: any = b;\n\
         try { r = (Object as any).name(); } catch (e) {}\n\
         r.m();\n",
        true,
    );
    assert!(!mono(&v), "the redefined Object.name runs: {v:?}");
}

/// KEEP (attack): a computed key that may name `name` or a function member
/// still calls the function member (`Object.assign` hands `b` on).
#[test]
fn ns_prim_call_keep_computed_key() {
    let v = verdicts(
        "const k = Math.random() > 2 ? \"name\" : \"assign\";\n\
         try { (Object as any)[k](b, { m: () => 2 }); } catch (e) {}\n\
         b.m();\n",
        true,
    );
    assert!(!mono(&v), "Object.assign may run and replace b.m: {v:?}");
}
