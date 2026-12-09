//! Rule COLLTHIS: a `Map`, `Set`, `WeakMap` or `WeakSet` prototype method
//! read as a value and called with a receiver that has no internal slot of
//! its kind (an object literal, a class instance, a function) throws a
//! TypeError at RequireInternalSlot before any argument is used (ECMA-262
//! 24.1.3, 24.2.4, 24.3.3, 24.4.3). Neither the receiver nor an argument
//! reaches other code.
use super::*;

fn at<'a>(pf: &'a ProgramFacts, src: &str, marker: &str, key: &str) -> Vec<&'a SiteFacts> {
    let m = src
        .find(marker)
        .unwrap_or_else(|| panic!("marker {marker}"));
    let start = src[..m].rfind('\n').map_or(0, |i| i + 1) as u32;
    let s: Vec<_> = (pf.sites.iter())
        .filter(|s| !s.is_call && s.key == key && (start..m as u32).contains(&s.byte_offset))
        .collect();
    assert!(!s.is_empty(), "no `{key}` site on the {marker} line");
    s
}

fn verdicts(pf: &ProgramFacts, src: &str, marker: &str, key: &str) -> String {
    format!(
        "{:?}",
        (at(pf, src, marker, key).iter())
            .map(|s| (&s.receivers, s.receiver_prims, s.top, &s.verdict))
            .collect::<Vec<_>>()
    )
}

fn proven(pf: &ProgramFacts, src: &str, marker: &str, key: &str) -> bool {
    (at(pf, src, marker, key).iter()).all(|s| !matches!(s.verdict, Verdict::No(_)))
}

/// Red on main: Feather PerryCode round 43. `store.has(2)` where `store`
/// may be a Map or an object literal whose `has` field holds
/// `Map.prototype.has` (TerminalInstance's `capabilities.has`, reached by a
/// coarse any-key field). On the literal the call was an unknown callee's,
/// which escaped the literal and so `p`, stored in it.
#[test]
fn a_map_method_held_by_a_literal_and_called_on_it_throws() {
    let src = "class P { x: number; constructor() { this.x = 1; } }\n\
        const real = new Map<number, number>();\n\
        const cfg: any = { a: 1 };\n\
        cfg.has = real.has;\n\
        const p = new P();\n\
        cfg.p = p;\n\
        function probe(store: any) { return store.has(2); }\n\
        try { console.log(probe(real), probe(cfg)); } catch (e) {}\n\
        console.log(cfg.p.x); // SITE\n";
    let pf = facts(src);
    let v = verdicts(&pf, src, "// SITE", "x");
    assert!(proven(&pf, src, "// SITE", "x"), "{v}");
}

/// Red on main: each collection method value called through `.call` with a
/// receiver of no collection kind (or of another one): the method throws at
/// its slot check, before it reads the argument `p`.
#[test]
fn a_collection_method_on_a_foreign_receiver_sinks_no_argument() {
    let cases = [
        ("Map.prototype.has", "{ k: 1 }"),
        ("Map.prototype.get", "new Set<number>()"),
        ("Map.prototype.set", "[1, 2]"),
        ("Map.prototype.forEach", "function () {}"),
        ("Set.prototype.add", "{ k: 1 }"),
        ("Set.prototype.has", "new Map<number, number>()"),
        ("WeakMap.prototype.set", "{ k: 1 }"),
        ("WeakSet.prototype.add", "new WeakMap<object, number>()"),
    ];
    let mut open = Vec::new();
    for (f, this) in cases {
        let src = format!(
            "class P {{ x: number; constructor() {{ this.x = 1; }} }}\n\
             const g: any = {f};\n\
             function tf(s: any, a: any) {{ return g.call(s, a, a); }}\n\
             const p = new P();\n\
             try {{ console.log(tf({this}, p)); }} catch (e) {{}}\n\
             console.log(p.x); // SITE\n"
        );
        let pf = facts(&src);
        if !proven(&pf, &src, "// SITE", "x") {
            open.push(format!(
                "{f} on {this}: {}",
                verdicts(&pf, &src, "// SITE", "x")
            ));
        }
    }
    assert!(open.is_empty(), "{open:#?}");
}

/// The rule leaves a receiver that may hold the slot alone: on a Map the
/// method runs its model (`get` returns what `set` stored).
#[test]
fn a_map_method_value_on_a_map_still_runs() {
    let src = "class P { x: number; constructor() { this.x = 1; } }\n\
        const m = new Map<number, P>();\n\
        const set: any = Map.prototype.set;\n\
        const get: any = Map.prototype.get;\n\
        set.call(m, 1, new P());\n\
        const q = get.call(m, 1);\n\
        console.log(q.x); // SITE\n";
    let pf = facts(src);
    let v = verdicts(&pf, src, "// SITE", "x");
    assert!(
        (at(&pf, src, "// SITE", "x").iter()).any(|s| s.receivers.iter().any(|r| r.contains('P'))),
        "{v}"
    );
}
