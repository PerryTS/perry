//! Rule R-BORN-ITER: an object a realm declaration makes with a builtin
//! iterator prototype (`fresh("%StringIteratorPrototype%")`, the declaration
//! of `String.prototype[@@iterator]`, ECMA-262 22.1.3.36) is the iterator
//! kind of that prototype (22.1.5.1), whatever receiver the method ran on.

use super::*;

/// The method taken as a value and called on a receiver that is no String
/// primitive: its declaration runs, not the String member's own model.
const ITERS: [&str; 3] = [
    "const o: any = { [Symbol.iterator]: SI, toString() { return 'ab'; } }; const it: any = o[Symbol.iterator]();",
    "const it: any = SI.call({ toString() { return 'ab'; } });",
    "const o: any = [1, 2]; o.si = SI; const it: any = o.si();",
];

fn program(iter: &str, body: &str) -> String {
    format!(
        "class A {{ p = 1; }} class B {{ p = 2; }}
        const SI: any = (String.prototype as any)[Symbol.iterator];
        const a = new A();
        {iter}
        {body}"
    )
}

fn sabotage() -> FactsConfig {
    FactsConfig {
        sabotage: Some("borniter".into()),
        ..Default::default()
    }
}

/// (some read of `p` has an unknown receiver, one may see `A`, one `B`).
fn reads(pf: &ProgramFacts) -> (bool, bool, bool) {
    let sites: Vec<_> = pf.sites.iter().filter(|s| s.key == "p").collect();
    assert!(!sites.is_empty(), "site p\n{}", pf.dump_text());
    let has = |c: &str| {
        sites
            .iter()
            .any(|s| s.top || s.receivers.iter().any(|r| r == c))
    };
    (sites.iter().any(|s| s.top), has("t.ts:A"), has("t.ts:B"))
}

#[test]
fn the_iterator_of_an_object_receiver_is_the_string_iterator() {
    for iter in ITERS {
        for body in [
            "const r = it.map((x: any) => a).toArray(); console.log(r[0].p);",
            "const s = it.map((x: any) => 'q' + x).join(', '); console.log(s, a.p);",
            "it.forEach((x: any) => { console.log(x, a.p); });",
            "const q: any = { a }; const r = it.next(); console.log(r.done ? 0 : q.a.p);",
        ] {
            let pf = facts(&program(iter, body));
            assert_eq!(
                reads(&pf),
                (false, true, false),
                "{iter} {body}\n{}",
                pf.dump_text()
            );
        }
        // Negative control `borniter`: `map` is an unknown method.
        let src = program(
            iter,
            "const r = it.map((x: any) => a).toArray(); console.log(r[0].p);",
        );
        let pf = facts_with(&src, sabotage());
        assert!(reads(&pf).0, "{iter}\n{}", pf.dump_text());
    }
}

/// It yields Strings: a callback, a spread and a `for-of` see them, never
/// the receiver's own elements.
#[test]
fn it_yields_strings() {
    for iter in ITERS {
        for body in [
            "for (const x of it) { const y: any = typeof x === 'string' ? a : new B(); console.log(y.p); }",
            "const y: any = [...it].map((x: any) => typeof x === 'string' ? a : new B()); console.log(y[0].p);",
            "it.forEach((x: any) => { const y: any = typeof x === 'string' ? a : new B(); console.log(y.p); });",
        ] {
            let pf = facts(&program(iter, body));
            assert_eq!(
                reads(&pf),
                (false, true, false),
                "{iter} {body}\n{}",
                pf.dump_text()
            );
        }
    }
}

/// The receiver's ToString still runs its program code (22.1.3.36 step 2).
#[test]
fn the_receivers_to_string_runs() {
    let pf = facts(&program(
        "const box: any = { v: a };
         const it: any = SI.call({ toString() { box.v = new B(); return 'ab'; } });",
        "console.log(it.map((x: any) => x).join(''), box.v.p);",
    ));
    assert_eq!(reads(&pf), (false, true, true), "{}", pf.dump_text());
}

/// The prototype takes adds: a member the program adds is what runs.
#[test]
fn a_member_added_to_the_prototype_is_called() {
    let add = "const P: any = Object.getPrototypeOf(''[Symbol.iterator]());";
    for iter in ITERS {
        for body in [
            "P.extra = function () { return new B(); }; console.log(it.extra().p);",
            "P.map = function () { return new B(); }; console.log(it.map((x: any) => a).p);",
            "let l: any = a; P.return = function () { l = new B(); return {}; };
             for (const x of it) { break; } console.log(l.p);",
        ] {
            let pf = facts(&program(iter, &format!("{add} {body}")));
            assert!(reads(&pf).2, "{iter} {body}\n{}", pf.dump_text());
        }
    }
}

/// Each iterator kind maps back from its prototype; no other prototype does.
#[test]
fn every_iterator_prototype_has_its_kind() {
    use crate::builtins::members::*;
    for k in [
        MAP_ITERATOR,
        SET_ITERATOR,
        STRING_ITERATOR,
        REGEXP_STRING_ITERATOR,
    ] {
        let (p, _) = image_locked_prototype(k).expect("a locked prototype");
        assert_eq!(iterator_kind_of_prototype(p), Some(k));
    }
    assert_eq!(
        iterator_kind_of_prototype("%ArrayIteratorPrototype%"),
        Some(ARRAY_ITERATOR)
    );
    for p in [
        "RegExp.prototype",
        "Date.prototype",
        "Array.prototype",
        "%IteratorPrototype%",
    ] {
        assert_eq!(iterator_kind_of_prototype(p), None, "{p}");
    }
}
