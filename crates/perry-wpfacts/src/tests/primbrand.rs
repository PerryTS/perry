//! Rule PRIMBRAND: a `RegExp`, `Map`, `Set`, `WeakMap` or `WeakSet`
//! prototype member read as a value and called with a primitive `this`
//! throws a TypeError before it reads an argument (ECMA-262 22.2.6: "If R
//! is not an Object" / RequireInternalSlot(this, [[RegExpMatcher]]);
//! 24.1.3, 24.2.4, 24.3.3, 24.4.3: RequireInternalSlot, 10.1.15 step 1).
//! No code runs and no argument reaches other code.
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

fn case(f: &str, this: &str) -> String {
    format!(
        "class P {{ x: number; constructor() {{ this.x = 1; }} }}\n\
         const g: any = {f};\n\
         function tf(s: any, a: any) {{ return g.call(s, a, a); }}\n\
         const p = new P();\n\
         try {{ console.log(tf({this}, p)); }} catch (e) {{}}\n\
         console.log(p.x); // SITE\n"
    )
}

/// Red on main: each member value called through `.call` on a string or a
/// number: the member throws at its receiver check, before it reads `p`.
#[test]
fn a_regexp_or_collection_member_on_a_primitive_sinks_no_argument() {
    let cases = [
        ("RegExp.prototype.test", "\"abc\""),
        ("RegExp.prototype.exec", "\"abc\""),
        ("RegExp.prototype[Symbol.replace]", "\"abc\""),
        ("RegExp.prototype.toString", "1"),
        ("Set.prototype.add", "\"abc\""),
        ("Set.prototype.has", "1"),
        ("Map.prototype.set", "\"abc\""),
        ("WeakMap.prototype.set", "true"),
        ("WeakSet.prototype.add", "\"abc\""),
    ];
    let mut open = Vec::new();
    for (f, this) in cases {
        let src = case(f, this);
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

/// Red on main: Feather PerryCode round 43/44, DOMPurify's `unapply`: the
/// captured member set mixes a string member with `RegExp.prototype.test`,
/// and `Reflect.apply` calls each on a string `this`
/// (`stringToLowerCase(element)`). `RegExp.prototype.test` on the string was
/// an opaque builtin call: its throw region took ⊤ and the arguments
/// escaped.
#[test]
fn dompurify_unapply_on_a_string_stays_known() {
    let src = "class P { x: number; constructor() { this.x = 1; } }\n\
        const { apply } = typeof Reflect !== 'undefined' && Reflect;\n\
        function unapply(func: any) {\n\
          return function (thisArg: any, ...args: any[]) { return apply(func, thisArg, args); };\n\
        }\n\
        const m: any = Math.random() > 0.5 ? RegExp.prototype.test : String.prototype.toLowerCase;\n\
        const lower = unapply(m);\n\
        const p = new P();\n\
        try { console.log(lower('ABC', p)); } catch (e) {}\n\
        console.log(p.x); // SITE\n";
    let pf = facts(src);
    let v = verdicts(&pf, src, "// SITE", "x");
    assert!(proven(&pf, src, "// SITE", "x"), "{v}");
}

/// Control: a member of a family the rule does not name keeps the unknown
/// callee's model on a primitive: `Promise.prototype.catch` is
/// Invoke(this, "then") (27.2.5.1), which reads `then` off the string's
/// chain and may call program code with `p`.
#[test]
fn a_promise_catch_on_a_primitive_stays_unknown() {
    let src = case("Promise.prototype.catch", "\"abc\"");
    let pf = facts(&src);
    let v = verdicts(&pf, &src, "// SITE", "x");
    assert!(!proven(&pf, &src, "// SITE", "x"), "{v}");
}

/// Rule ERRSTR-PRIM, red without it (`PERRY_FACTS_ERRSTR_PRIM=0`):
/// `Error.prototype.toString` called through `.call` on a string, number
/// or boolean throws a TypeError at step 2 (ECMA-262 20.5.3.4, perry-runtime
/// `error_prototype_to_string_thunk`) before it reads `name`: it hands `p`
/// to no code, and what the call throws is the runtime's TypeError, no
/// unknown value (d_react_ssr seed s8b, react-dom-server-legacy 4842:22).
#[test]
fn error_to_string_on_a_primitive_throws_and_sinks_no_argument() {
    let mut open = Vec::new();
    for this in ["\"abc\"", "1", "true"] {
        let src = case("Error.prototype.toString", this);
        let pf = facts(&src);
        if !proven(&pf, &src, "// SITE", "x") {
            open.push(format!(
                "on {this}: {}",
                verdicts(&pf, &src, "// SITE", "x")
            ));
        }
        let src = format!(
            "const g: any = Error.prototype.toString;\n\
             let r: any = {{ x: 1 }};\n\
             try {{ g.call({this}); }} catch (e) {{ r = e; }}\n\
             console.log(r.x); // SITE\n"
        );
        let pf = facts(&src);
        if at(&pf, &src, "// SITE", "x").iter().any(|s| s.top) {
            open.push(format!(
                "caught on {this}: {}",
                verdicts(&pf, &src, "// SITE", "x")
            ));
        }
    }
    assert!(open.is_empty(), "{open:#?}");
}
