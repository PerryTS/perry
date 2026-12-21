//! Rule R-FAM (BOUND1 §2, owner 2026-12-07): a computed read of a builtin
//! chain under a key with no finite name set yields ONE summary value per
//! member set, `Native::Family`, not one token per member.
//! It is an exact abstract value ("a member of the chain under a name the
//! shape admits"): a call runs each member's own model, a property read
//! joins the members', a write through it is seen by an exact read of a
//! member, and its identity is "maybe" each member. A finite name set keeps
//! its exact members.
//!
//! Key tests (`one_*`, `no_member_*`, `field_holds_one_*`) fail with the
//! negative control `PERRY_FACTS_RFAM=0` (or sabotage `fam`); the contract
//! tests pass either way (the summary means what the members meant).

use super::*;
use crate::model::{Model, TokKind};
use std::cell::RefCell;

thread_local! {
    /// Per solved node holding a builtin function value: (label, the
    /// builtin function values' names, sorted).
    static SOLVED: RefCell<Vec<(&'static str, Vec<String>)>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn record(m: &Model) {
    let mut v = Vec::new();
    for (i, n) in m.nodes.iter().enumerate() {
        let mut names: Vec<String> = n
            .pts
            .to_sorted()
            .into_iter()
            .filter(|&t| matches!(m.toks[t as usize], TokKind::BuiltinFn(_)))
            .map(|t| m.tok_name(t))
            .collect();
        if names.is_empty() {
            continue;
        }
        names.sort();
        names.dedup();
        v.push((m.labels[i], names));
    }
    SOLVED.with_borrow_mut(|s| *s = v);
}

fn solved() -> Vec<(&'static str, Vec<String>)> {
    SOLVED.with_borrow(|s| s.clone())
}

/// The builtin function values of the `builtin-chain-any` nodes.
fn chain_any_values() -> Vec<String> {
    let mut out: Vec<String> = solved()
        .into_iter()
        .filter(|(l, _)| *l == "builtin-chain-any")
        .flat_map(|(_, v)| v)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The receiver relay of one declared run of a native (`arr-recv`, one per
/// (call, entry)): a member the summary's call runs holds its own value
/// there, as a call of that member by name does. It is no value set the
/// program's values flow through.
const RUN_RELAY: &str = "arr-recv";

/// Every builtin function value of any node (but run relays) whose name
/// starts with `p`.
fn values_with_prefix(p: &str) -> Vec<String> {
    let mut out: Vec<String> = solved()
        .into_iter()
        .filter(|(l, _)| *l != RUN_RELAY)
        .flat_map(|(_, v)| v)
        .filter(|n| n.starts_with(p))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The labels of the nodes holding a value whose name starts with `p`.
fn labels_with_prefix(p: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = solved()
        .into_iter()
        .filter(|(l, v)| *l != RUN_RELAY && v.iter().any(|n| n.starts_with(p)))
        .map(|(l, _)| l)
        .collect();
    out.sort();
    out.dedup();
    out
}

const UNKNOWN_KEY: &str = "const k: string = process.argv[2] ?? \"push\";\n";

/// A computed read of `Array.prototype` under an unknown key: one token.
#[test]
fn one_summary_token_for_a_computed_array_prototype_read() {
    let src = format!(
        "{UNKNOWN_KEY}const f: any = (Array.prototype as any)[k];\nconsole.log(typeof f);\n"
    );
    let pf = facts(&src);
    let vals = chain_any_values();
    let fam: Vec<&String> = vals
        .iter()
        .filter(|n| n.starts_with("builtin-fn-family:"))
        .collect();
    let members: Vec<&String> = vals
        .iter()
        .filter(|n| n.starts_with("builtin-fn:Array.prototype."))
        .collect();
    assert_eq!(fam.len(), 1, "{vals:?}\n{}", pf.dump_text());
    assert!(fam[0].starts_with("builtin-fn-family:Array"), "{vals:?}");
    assert!(members.is_empty(), "{members:?}");
}

/// The member values never enter a value set: no node anywhere holds an
/// `Array.prototype` method token, also after the summary is called, read
/// and passed around.
#[test]
fn no_member_token_in_any_value_set() {
    let src = format!(
        "{UNKNOWN_KEY}class H {{ v: any = null; }}\n\
         const f: any = (Array.prototype as any)[k];\n\
         const a: any[] = [1, 2];\n\
         const h = new H();\n\
         h.v = f;\n\
         const r = f.call(a, (x: any) => x);\n\
         console.log(r, f.name, f.length, h.v === f);\n"
    );
    let pf = facts(&src);
    let members = values_with_prefix("builtin-fn:Array.prototype.");
    assert!(
        members.is_empty(),
        "{members:?} at {:?}\n{}",
        labels_with_prefix("builtin-fn:Array.prototype."),
        pf.dump_text()
    );
    assert_eq!(
        values_with_prefix("builtin-fn-family:Array.prototype").len(),
        1
    );
}

/// A field that holds the read holds one function value, not one per member.
#[test]
fn field_holds_one_function_value() {
    let src = format!(
        "{UNKNOWN_KEY}class R {{ v: any; constructor(v: any) {{ this.v = v; }} }}\n\
         const r = new R((Array.prototype as any)[k]);\n\
         console.log(r.v);\n"
    );
    let pf = facts(&src);
    let v = field(tmpl(&pf, "R"), "v");
    assert!(!v.kind.top, "{}", pf.dump_text());
    assert_eq!(v.kind.funcs, 1, "{:?}\n{}", v.kind, pf.dump_text());
}

/// A call of the summary runs each member's model: `push` stores its
/// argument into the receiver's elements, `map` / `forEach` call the
/// callback with the receiver's elements. No unknown-callee escape.
#[test]
fn a_call_runs_push_and_map_effects() {
    let src = format!(
        "{UNKNOWN_KEY}class P {{ x = 1; }}\nclass Q {{ y = 2; }}\n\
         class H1 {{ v: any = null; }}\nclass H2 {{ v: any = null; }}\n\
         const f: any = (Array.prototype as any)[k];\n\
         const a: any[] = [];\n\
         f.call(a, new P());\n\
         const h1 = new H1();\n\
         h1.v = a[0];\n\
         const h2 = new H2();\n\
         const b: any[] = [new Q()];\n\
         f.call(b, (e: any) => {{ h2.v = e; }});\n\
         console.log(h1.v, h2.v);\n"
    );
    let pf = facts(&src);
    let d = pf.dump_text();
    let v1 = field(tmpl(&pf, "H1"), "v");
    assert!(
        v1.kind.objs.iter().any(|o| o.ends_with(":P")),
        "{:?}\n{d}",
        v1.kind
    );
    let v2 = field(tmpl(&pf, "H2"), "v");
    assert!(
        v2.kind.objs.iter().any(|o| o.ends_with(":Q")),
        "{:?}\n{d}",
        v2.kind
    );
    // `push`, `map` and the rest declare their contracts: the summary's
    // call hands the argument to no unknown code.
    assert!(tmpl(&pf, "Q").escape.is_none(), "{d}");
}

/// `f.name` / `f.length` read the members' own data and
/// `Function.prototype`'s chain: a String and a Number, never ⊤.
#[test]
fn member_reads_are_the_union() {
    let src = format!(
        "{UNKNOWN_KEY}class S {{ n: any; l: any; constructor(n: any, l: any) {{ this.n = n; this.l = l; }} }}\n\
         const f: any = (Array.prototype as any)[k];\n\
         const s = new S(f.name, f.length);\n\
         console.log(s.n, s.l);\n"
    );
    let pf = facts(&src);
    let d = pf.dump_text();
    let n = field(tmpl(&pf, "S"), "n");
    assert!(
        !n.kind.top && n.kind.prims & crate::model::prim::STR != 0,
        "{:?}\n{d}",
        n.kind
    );
    let l = field(tmpl(&pf, "S"), "l");
    assert!(
        !l.kind.top && l.kind.prims & crate::model::prim::NUM != 0,
        "{:?}\n{d}",
        l.kind
    );
}

/// Identity of a summary is "maybe": `f === Array.prototype.push` may be
/// true and may be false, and the branch under it runs.
#[test]
fn identity_is_maybe() {
    let src = format!(
        "{UNKNOWN_KEY}class P {{ x = 1; }}\n\
         class B {{ v: any; constructor(v: any) {{ this.v = v; }} }}\n\
         class H {{ v: any = null; }}\n\
         const f: any = (Array.prototype as any)[k];\n\
         const h = new H();\n\
         if (f === Array.prototype.push) {{ h.v = new P(); }}\n\
         const b = new B(f === Array.prototype.push);\n\
         console.log(b.v, h.v);\n"
    );
    let pf = facts(&src);
    let d = pf.dump_text();
    let b = field(tmpl(&pf, "B"), "v");
    assert_eq!(b.kind.prims, crate::model::prim::BOOL, "{:?}\n{d}", b.kind);
    let h = field(tmpl(&pf, "H"), "v");
    assert!(
        h.kind.objs.iter().any(|o| o.ends_with(":P")),
        "{:?}\n{d}",
        h.kind
    );
}

/// A write through the summary is seen by an exact read of a member, and a
/// write onto a member is seen by a read through the summary.
#[test]
fn writes_through_the_summary_and_the_member_meet() {
    let src = format!(
        "{UNKNOWN_KEY}class P {{ x = 1; }}\nclass Q {{ y = 2; }}\n\
         class H1 {{ v: any = null; }}\nclass H2 {{ v: any = null; }}\n\
         const f: any = (Array.prototype as any)[k];\n\
         f.tag = new P();\n\
         const g: any = Array.prototype.push;\n\
         g.mark = new Q();\n\
         const h1 = new H1();\n\
         h1.v = g.tag;\n\
         const h2 = new H2();\n\
         h2.v = f.mark;\n\
         console.log(h1.v, h2.v);\n"
    );
    let pf = facts(&src);
    let d = pf.dump_text();
    let v1 = field(tmpl(&pf, "H1"), "v");
    assert!(
        v1.kind.objs.iter().any(|o| o.ends_with(":P")),
        "{:?}\n{d}",
        v1.kind
    );
    let v2 = field(tmpl(&pf, "H2"), "v");
    assert!(
        v2.kind.objs.iter().any(|o| o.ends_with(":Q")),
        "{:?}\n{d}",
        v2.kind
    );
}

/// A finite name set keeps the exact members: no summary.
#[test]
fn a_finite_key_keeps_the_exact_members() {
    let src = "const k = Math.random() < 0.5 ? \"push\" : \"map\";\n\
               const f: any = (Array.prototype as any)[k];\n\
               console.log(typeof f);\n";
    let pf = facts(src);
    let fam = values_with_prefix("builtin-fn-family:");
    assert!(fam.is_empty(), "{fam:?}\n{}", pf.dump_text());
    let vals = values_with_prefix("builtin-fn:Array.prototype.");
    assert_eq!(
        vals,
        [
            "builtin-fn:Array.prototype.map",
            "builtin-fn:Array.prototype.push"
        ],
        "{}",
        pf.dump_text()
    );
}

/// The members of families `fams` in value sets are only those the
/// program reads by name (at most `named` each), never the chain's whole
/// table, and the solve ends with facts (not over the bound).
fn no_member_flood(src: &str, fams: &[(&str, usize)]) {
    let pf = facts(src);
    assert!(!pf.dump_text().is_empty());
    for &(f, named) in fams {
        let p = format!("builtin-fn:{f}.prototype.");
        let members = values_with_prefix(&p);
        assert!(
            members.len() <= named,
            "{f}: {members:?} at {:?}\n{src}\n{}",
            labels_with_prefix(&p),
            pf.dump_text()
        );
    }
}

/// Seed fixture (PCFB4 seenScanCode, workbench.js key-code table): a
/// table's element is the key of an array read; the key holds Numbers and
/// an any-string, so the read is the any-key read of `Array.prototype`.
#[test]
fn seed_seen_scan_code_any_string_key_has_no_member_flood() {
    no_member_flood(
        "const extra: string = process.argv[2] ?? \"x\";\n\
         const mappings: any[] = [[1, \"KeyA\", 65], [2, extra, 66]];\n\
         const seenScanCode: any[] = [];\n\
         const seenKeyCode: any[] = [];\n\
         for (const m of mappings) {\n\
           const scanCode = m[0]; const code = m[1]; const keyCode = m[2];\n\
           if (!seenScanCode[scanCode]) { seenScanCode[scanCode] = code; }\n\
           if (!seenKeyCode[code]) { seenKeyCode[code] = keyCode; }\n\
         }\n\
         console.log(seenScanCode.length, seenKeyCode.length);\n",
        &[("Array", 0)],
    );
}

/// Seed fixture (pino @pinojs/redact deepClone / cloneSelectively): a
/// for-in over a logged value copies `obj[key]` for arrays, Dates and
/// strings, so every family's any-key read reaches the clone.
#[test]
fn seed_redact_clone_family_reads_have_no_member_flood() {
    no_member_flood(
        "function deepClone(obj: any): any {\n\
           if (obj === null || typeof obj !== \"object\") return obj;\n\
           if (obj instanceof Date) return new Date(obj.getTime());\n\
           const clone = Object.create(Object.getPrototypeOf(obj));\n\
           for (const key in obj) {\n\
             if (Object.prototype.hasOwnProperty.call(obj, key)) clone[key] = deepClone(obj[key]);\n\
           }\n\
           return clone;\n\
         }\n\
         function pick(source: any, path: string[]): any {\n\
           let v = source;\n\
           for (const p of path) { if (v == null) return v; v = v[p]; }\n\
           return v;\n\
         }\n\
         const path = (process.argv[2] ?? \"a.b\").split(\".\");\n\
         const logged: any = { a: [1, 2], d: new Date(0), s: \"text\", n: { b: \"x\" } };\n\
         const c = deepClone(logged);\n\
         const v = pick(c, path);\n\
         console.log(JSON.stringify(c), typeof v, v && v.length);\n",
        // By name: the `join` / `toString` of `JSON.stringify`'s arrays,
        // and a Date's `toJSON`, `toString`, `valueOf` (JSON.stringify,
        // ToPrimitive).
        &[("Array", 2), ("Date", 3), ("String", 0)],
    );
}

// Rule R-ISET (FANOUT1): a namespace's computed read under a key with no
// finite name set yields its static functions as one summary value, as
// R-FAM does for a chain; a store through it is one field of the summary,
// and each member's named read joins it (`native_holders`).

const UNKNOWN_STATIC: &str = "const k: string = Object.keys(JSON.parse('{\"assign\":1}'))[0];\n";

/// A computed read of `Object` under an unknown key: no static function of
/// `Object` enters a value set one token each; a summary does.
#[test]
fn iset_one_summary_token_for_a_computed_namespace_read() {
    let src = format!(
        "{UNKNOWN_STATIC}const f: any = (Object as any)[k];\nconsole.log(typeof f, f === Object.keys);\n"
    );
    let pf = facts(&src);
    let statics: Vec<String> = values_with_prefix("builtin-fn:Object.")
        .into_iter()
        .filter(|n| !n.starts_with("builtin-fn:Object.prototype."))
        .filter(|n| n != "builtin-fn:Object.keys")
        .collect();
    assert!(
        statics.is_empty(),
        "{statics:?} at {:?}\n{}",
        labels_with_prefix("builtin-fn:Object."),
        pf.dump_text()
    );
    let fam = values_with_prefix("builtin-fn-family:");
    assert!(!fam.is_empty(), "{}", pf.dump_text());
}

/// A finite name set keeps the exact statics: no summary of them.
#[test]
fn iset_a_finite_key_keeps_the_exact_statics() {
    let src = "const k = Math.random() < 0.5 ? \"assign\" : \"keys\";\n\
               const f: any = (Object as any)[k];\n\
               console.log(typeof f);\n";
    let pf = facts(src);
    let vals = values_with_prefix("builtin-fn:Object.");
    assert_eq!(
        vals,
        ["builtin-fn:Object.assign", "builtin-fn:Object.keys"],
        "{}",
        pf.dump_text()
    );
}

const ISET_WRITE: &str = "class P { x = 1; }\nclass Q { y = 2; }\n\
     class H1 { v: any = null; }\nclass H2 { v: any = null; }\nclass H3 { v: any = null; }\n\
     const f: any = (Object as any)[k];\n\
     f.tag = new P();\n\
     const g: any = Object.freeze;\n\
     g.mark = new Q();\n\
     const h1 = new H1();\n\
     h1.v = (Object.assign as any).tag;\n\
     const h2 = new H2();\n\
     h2.v = f.mark;\n\
     const h3 = new H3();\n\
     h3.v = (String.fromCharCode as any).tag;\n\
     console.log(h1.v, h2.v, h3.v);\n";

/// A write through the summary is seen by a named read of a member, a
/// write onto a member by a read through the summary, and a function the
/// summary is not sees neither.
#[test]
fn iset_writes_through_the_summary_and_the_member_meet() {
    let src = format!("{UNKNOWN_STATIC}{ISET_WRITE}");
    let pf = facts(&src);
    let d = pf.dump_text();
    let v1 = field(tmpl(&pf, "H1"), "v");
    assert!(
        v1.kind.objs.iter().any(|o| o.ends_with(":P")),
        "{:?}\n{d}",
        v1.kind
    );
    let v2 = field(tmpl(&pf, "H2"), "v");
    assert!(
        v2.kind.objs.iter().any(|o| o.ends_with(":Q")),
        "{:?}\n{d}",
        v2.kind
    );
    let v3 = field(tmpl(&pf, "H3"), "v");
    assert!(
        !v3.kind.objs.iter().any(|o| o.ends_with(":P")),
        "{:?}\n{d}",
        v3.kind
    );
}

/// Negative control `isetread`: a member's read skips the summaries, so the
/// write through the summary is lost (the test above is what catches it).
#[test]
fn iset_read_sabotage_loses_the_write() {
    let src = format!("{UNKNOWN_STATIC}{ISET_WRITE}");
    let cfg = FactsConfig {
        sabotage: Some("isetread".to_string()),
        ..FactsConfig::default()
    };
    let pf = facts_with(&src, cfg);
    let v1 = field(tmpl(&pf, "H1"), "v");
    assert!(
        !v1.kind.objs.iter().any(|o| o.ends_with(":P")),
        "{:?}\n{}",
        v1.kind,
        pf.dump_text()
    );
}
