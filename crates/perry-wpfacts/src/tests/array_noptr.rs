//! R-NOPTR-ELEM (`ArrRep::noptr`): a plain Array token whose element node
//! holds no object, String, BigInt or Symbol value holds no pointer in any
//! element word for its whole life. Every element path writes the element
//! node, so one pointer stored anywhere, by any path, takes the claim away.

use super::array_reps::reps_with;
use crate::bindings::{ElemRep, Rep};
use crate::FactsConfig;

const READ: &str = "\nlet s = 0;\nfor (let i = 0; i < 4; i++) { if (A[i]) s++; }\nconsole.log(s);";

/// `Some(noptr)` when `A` is a Boxed-element `Arr`, `None` when it has no
/// array rep or Number elements.
fn np(src: &str) -> Option<bool> {
    let src = format!("{src}{READ}");
    match reps_with(&src, FactsConfig::default()).get("A") {
        Some(Rep::Arr(a)) if a.elem == ElemRep::Boxed => Some(a.noptr),
        Some(Rep::Arr(a)) => {
            assert!(a.noptr, "Number elements are never pointers: {a:?}");
            None
        }
        _ => None,
    }
}

#[test]
fn flags_and_specials_hold_no_pointer() {
    // The Sieve shape: a Boolean flag array filled by a loop.
    assert_eq!(
        np("const A = new Array(8);\nfor (let i = 0; i < 8; i++) A[i] = true;\nA[3] = false;"),
        Some(true)
    );
    assert_eq!(
        np("const A: any[] = [true, false, null, undefined];\nA[0] = 2.5;"),
        Some(true)
    );
    assert_eq!(
        np("const A: any[] = [true, false, 1, 2];\nA.push(null);"),
        Some(true)
    );
}

/// A Boxed rep's name says `np`; Number elements imply it.
#[test]
fn the_name_shows_np_beside_boxed_elements() {
    let src = format!("const A: any[] = [true, false, true, false];\nA[0] = null;{READ}");
    let r = reps_with(&src, FactsConfig::default());
    let name = r.get("A").expect("A").name();
    assert!(
        name.starts_with("arr<boxed,") && name.ends_with(",np>"),
        "{name}"
    );
}

/// Attack list: every path that may write a pointer into an element.
#[test]
fn any_pointer_store_takes_the_claim_away() {
    let base = "const A: any[] = [true, false, true, false];\n";
    for store in [
        "A.push({});",
        "A[0] = \"s\";",
        "A[1] = 1n;",
        "A[2] = Symbol(\"x\");",
        "A[0] = [1];",
        "A[0] = () => 1;",
        "A[1] += \"s\";",
        "A.unshift({});",
        "A.splice(1, 0, {});",
        "A.fill({} as any);",
        "Object.defineProperty(A, \"0\", { value: {} });",
        "Object.assign(A, { 0: {} });",
        "Reflect.set(A, 0, {});",
        "const o: any = {}; A[0] = o; A[0] = null;",
        "declare function external(x: unknown): void;\nexternal(A);",
        // Aliases of A: a parameter, an object field, a closure, a call
        // receiver, a string key, a for-in key, `arguments`.
        "function f(x: any[]) { x[1] = {}; }\nf(A);",
        "const o = { a: A };\no.a[1] = {};",
        "const g = () => { A[1] = { k: 1 }; };\ng();",
        "Array.prototype.push.call(A, {});",
        "A[\"1\"] = {};",
        "for (const k in A) { A[k as any] = {}; }",
        "function h(a: any[]) { (arguments as any)[0][1] = {}; }\nh(A);",
        "const B = A;\nB.unshift({});",
    ] {
        let src = format!("{base}{store}");
        assert_ne!(np(&src), Some(true), "{src}");
    }
    for birth in [
        "const A: any[] = [true, {}, false, true];",
        "const A: any[] = [true, \"s\", false, true];",
        "const A: any[] = Array.of(true, {}, false, true);",
        "const A: any[] = new Array(4).fill(\"s\");",
    ] {
        assert_ne!(np(birth), Some(true), "{birth}");
    }
}
