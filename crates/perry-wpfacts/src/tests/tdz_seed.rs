//! A `let`/`const` a hoisted function declaration reads is forward-captured
//! and its cell is seeded with the dead-zone marker (`PreallocateTdzBoxes`).
//! The marker is not a value: a program read that finds it throws a
//! ReferenceError (`js_box_get_bits`), so only initialized values flow out
//! of the read. A class that is evaluated before the initializer holds a
//! one-element cell, which is empty in the dead zone.

use super::*;

fn sites_of<'a>(pf: &'a ProgramFacts, key: &str) -> Vec<&'a crate::SiteFacts> {
    let v: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
    assert!(!v.is_empty(), "site {key} in\n{}", pf.dump_text());
    v
}

#[test]
fn hoisted_declaration_calls_a_const_arrow() {
    // `f` is read inside the hoisted `g`: its cell is TDZ-seeded, and the
    // call's callee is `f` alone.
    let pf = facts(
        "function run() { const f = () => 1; function g() { return f() } return g(); }
        run();",
    );
    for s in sites_of(&pf, "()") {
        assert!(
            !s.targets.is_empty() && !matches!(s.verdict, Verdict::No(_)),
            "{:?} {:?}\n{}",
            s.targets,
            s.verdict,
            pf.dump_text()
        );
    }
}

#[test]
fn hoisted_declaration_reads_a_string_let() {
    // chess tui `run()`: `let pending = ""` read inside `function receive`.
    let pf = facts(
        "function run() { let pending = \"\";
           function receive(s: string) { pending += s; return pending.indexOf(\"x\") + pending.length }
           return receive(\"a\"); }
        run();",
    );
    let idx = sites_of(&pf, "indexOf");
    assert!(
        idx.iter().all(|s| s.verdict == Verdict::NativeMember),
        "{:?}\n{}",
        idx.iter().map(|s| &s.verdict).collect::<Vec<_>>(),
        pf.dump_text()
    );
    let len = sites_of(&pf, "length");
    assert!(
        len.iter().all(|s| s.verdict == Verdict::OwnLength),
        "{:?}\n{}",
        len.iter().map(|s| &s.verdict).collect::<Vec<_>>(),
        pf.dump_text()
    );
}

#[test]
fn a_class_capture_keeps_the_dead_zone_undefined() {
    // The class is evaluated and constructed while `x` is in its dead zone:
    // it holds the cell `x` is stored in. A method checks that the cell is
    // filled (its `length`), then reads the element.
    let pf = facts(
        "function run() {
           class C { n() { return x.length } static s() { return x.length } }
           const c = new C();
           let x = \"abc\";
           return c.n() + C.s(); }
        run();",
    );
    // Both reads run after `x` is initialised (the methods are called after
    // the `let`, node prints 6): a String, plus the dead-zone `undefined` as
    // a TypeError arm (TESTRULE1 B5).
    let (cell, reads): (Vec<_>, Vec<_>) = sites_of(&pf, "length")
        .into_iter()
        .partition(|s| s.receivers.iter().all(|r| r.contains("[lit#")));
    assert!(cell.iter().all(|s| s.verdict == Verdict::OwnLength));
    assert_eq!(reads.len(), 2, "{}", pf.dump_text());
    for s in reads {
        assert!(
            s.verdict == Verdict::OwnLength
                && s.receivers
                    .iter()
                    .any(|r| r == "primitive:undefined (TypeError)"),
            "{:?}\n{}",
            s.verdict,
            pf.dump_text()
        );
    }
}
