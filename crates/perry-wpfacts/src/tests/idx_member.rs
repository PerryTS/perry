//! Rule R-IDX-MEMBER: where `A.indexOf(x)` found an index (`A.includes(x)`
//! is true), `x` is one of the values an index read of `A` gives (ECMA-262
//! 23.1.3.17 steps 9-10: IsStrictlyEqual with the element; 23.1.3.16:
//! SameValueZero). The allowlist idiom of three.js `parseTrackName`
//! (`_supportedObjectNames.indexOf(objectName) !== -1`): a generated String
//! becomes one of four constants. `PERRY_FACTS_IDX_MEMBER=0`: off.

use super::*;

/// Is `o[f(..)].v` proven? `o` has the four allowlisted keys only, so the
/// read is of a `P` exactly when the key is one of them.
fn proven_env(body: &str, on: bool) -> bool {
    let src = format!(
        r#"
        class P {{ v: number; constructor() {{ this.v = 1; }} }}
        const o: any = {{ material: new P(), materials: new P(), bones: new P(), map: new P() }};
        const ok = ['material', 'materials', 'bones', 'map'];
        {body}
        const r = f(process.argv[2] + '');
        if (r !== undefined) console.log(o[r].v);
    "#
    );
    let v = if on { "1" } else { "0" };
    let pf = crate::provenance::with_env(&[("PERRY_FACTS_IDX_MEMBER", v)], || facts(&src));
    let s: Vec<_> = pf.sites.iter().filter(|s| s.key == "v").collect();
    !s.is_empty() && s.iter().all(|s| s.verdict == Verdict::T0Mono)
}

fn proven(body: &str) -> bool {
    proven_env(body, true)
}

const HEAD: &str = "const d = s.lastIndexOf('.'); const x = s.substring(d + 1);";

fn f(tail: &str) -> String {
    format!("function f(s: string): any {{ {HEAD} {tail} }}")
}

#[test]
fn found_index_narrows_to_the_elements() {
    let b = f("return ok.indexOf(x) !== -1 ? x : undefined;");
    assert!(proven(&b));
    assert!(!proven_env(&b, false), "the fixture needs the rule");
}

#[test]
fn every_exact_form_narrows() {
    for tail in [
        "if (ok.indexOf(x) === -1) return undefined; return x;",
        "if (ok.indexOf(x) === -1) { return undefined; } else { return x; }",
        "return ok.indexOf(x) > -1 ? x : undefined;",
        "return ok.indexOf(x) >= 0 ? x : undefined;",
        "return -1 !== ok.indexOf(x) ? x : undefined;",
        "return !(ok.indexOf(x) < 0) ? x : undefined;",
        "return ~ok.indexOf(x) ? x : undefined;",
        "return ok.includes(x) ? x : undefined;",
        "return ok.indexOf(x, 1) !== -1 ? x : undefined;",
        "return ok.indexOf(x) !== -1 && s.length > 0 ? x : undefined;",
    ] {
        assert!(proven(&f(tail)), "{tail}");
    }
}

#[test]
fn the_other_side_and_other_tests_narrow_nothing() {
    for tail in [
        "return ok.indexOf(x) === -1 ? x : undefined;",
        "return ok.indexOf(x) !== 0 ? x : undefined;",
        "return ok.indexOf(x) > 0 ? undefined : x;",
        "return ok.lastIndexOf(s) !== -1 ? x : undefined;",
        "return !ok.includes(x) ? x : undefined;",
    ] {
        assert!(!proven(&f(tail)), "{tail}");
    }
}

#[test]
fn a_write_after_the_test_ends_it() {
    let b =
        "function f(s: string): any { const d = s.lastIndexOf('.'); let x = s.substring(d + 1); \
         if (ok.indexOf(x) !== -1) { x = s; return x; } return undefined; }"
            .to_string();
    assert!(!proven(&b));
    let b =
        "function f(s: string): any { const d = s.lastIndexOf('.'); let x = s.substring(d + 1); \
         return ok.indexOf(x, (x = s, 0)) !== -1 ? x : undefined; }"
            .to_string();
    assert!(!proven(&b));
}

#[test]
fn a_receiver_that_is_no_array_narrows_nothing() {
    // A String searches for a substring (22.1.3.9): `x` is no element.
    assert!(!proven(&f(
        "const str: any = 'material,bones'; return str.indexOf(x) !== -1 ? x : undefined;"
    )));
    // An object's own `indexOf`.
    assert!(!proven(&f(
        "const fake: any = { indexOf(q: string) { return 0; } }; return fake.indexOf(x) !== -1 ? x : undefined;"
    )));
    // A subclass that overrides it.
    assert!(!proven(&format!(
        "class L extends Array<string> {{ indexOf(q: string) {{ return 0; }} }}\n{}",
        f("const l = new L(); l.push('map'); return l.indexOf(x) !== -1 ? x : undefined;")
    )));
}

#[test]
fn an_unknown_element_narrows_nothing_and_a_later_one_is_seen() {
    assert!(!proven(&f(
        "ok.push(s); return ok.indexOf(x) !== -1 ? x : undefined;"
    )));
    // A constant stored after the test is an element of the same set: the
    // key may be it, and `o` has no such key.
    let b = format!(
        "{}\nok.push('toString');",
        f("return ok.indexOf(x) !== -1 ? x : undefined;")
    );
    assert!(!proven(&b));
}

/// The narrowed value is each element and nothing else: with `P` under
/// one key and `Q` (another layout) under the other, the read is of one
/// class exactly when the list holds one of the two keys, also when the
/// second key is stored after the test ran.
#[test]
fn each_element_reaches_the_narrowed_value() {
    let run = |list: &str, after: &str| {
        let src = format!(
            r#"
            class P {{ v: number; constructor() {{ this.v = 1; }} }}
            class Q {{ w: number; v: number; constructor() {{ this.w = 0; this.v = 2; }} }}
            const o: any = {{ material: new P(), bones: new Q() }};
            const ok: string[] = [{list}];
            function f(s: string): any {{ {HEAD} return ok.indexOf(x) !== -1 ? x : undefined; }}
            const r = f(process.argv[2] + "");
            if (r !== undefined) console.log(o[r].v);
            {after}
        "#
        );
        let pf = facts(&src);
        let s: Vec<_> = pf.sites.iter().filter(|s| s.key == "v").collect();
        !s.is_empty() && s.iter().all(|s| s.verdict == Verdict::T0Mono)
    };
    assert!(run("\"material\"", ""));
    assert!(run("\"bones\"", ""));
    assert!(!run("\"material\", \"bones\"", ""));
    assert!(!run("\"material\"", "ok.push(\"bones\");"));
    assert!(!run("\"material\"", "ok[3] = \"bones\";"));
    assert!(!run(
        "",
        "ok.unshift(\"material\"); ok.splice(0, 0, \"bones\");"
    ));
    assert!(run("", "ok.push(\"material\");"));
}

/// The negative control: with one element dropped from the filter
/// (`PERRY_FACTS_SABOTAGE=idxmember`) the two-class read is claimed to be
/// of one class, which is wrong.
#[test]
fn a_dropped_element_is_a_wrong_claim() {
    let src = format!(
        r#"
        class P {{ v: number; constructor() {{ this.v = 1; }} }}
        class Q {{ w: number; v: number; constructor() {{ this.w = 0; this.v = 2; }} }}
        const o: any = {{ material: new P(), bones: new Q() }};
        const ok: string[] = ["material", "bones"];
        function f(s: string): any {{ {HEAD} return ok.indexOf(x) !== -1 ? x : undefined; }}
        const r = f(process.argv[2] + "");
        if (r !== undefined) console.log(o[r].v);
    "#
    );
    let mono = |pf: &ProgramFacts| {
        let s: Vec<_> = pf.sites.iter().filter(|s| s.key == "v").collect();
        !s.is_empty() && s.iter().all(|s| s.verdict == Verdict::T0Mono)
    };
    assert!(!mono(&facts(&src)));
    let pf = crate::provenance::with_env(&[("PERRY_FACTS_SABOTAGE", "idxmember")], || facts(&src));
    assert!(mono(&pf), "the sabotage must be seen");
}

/// A condition that writes the array binding narrows nothing: the value was
/// found in the array the binding held when the search ran, the filter reads
/// the binding afterwards. `ok` holds a key `o` lacks, `other` does not.
#[test]
fn a_condition_that_writes_the_array_narrows_nothing() {
    let run = |decl: &str, inner: &str, test: &str| {
        let src = format!(
            r#"
            class P {{ v: number; constructor() {{ this.v = 1; }} }}
            const o: any = {{ material: new P() }};
            {decl}
            function f(s: string): any {{ {inner} {HEAD} return {test} ? x : undefined; }}
            const r = f(process.argv[2] + "");
            if (r !== undefined) console.log(o[r].v);
        "#
        );
        let pf = facts(&src);
        let s: Vec<_> = pf.sites.iter().filter(|s| s.key == "v").collect();
        !s.is_empty() && s.iter().all(|s| s.verdict == Verdict::T0Mono)
    };
    let binds =
        r#"let ok: string[] = ["material", "toString"]; const other: string[] = ["material"];"#;
    for (decl, inner) in [(binds, ""), ("", binds)] {
        for test in [
            "ok.indexOf(x, (ok = other, 0)) !== -1",
            "ok.indexOf(x) !== -1 && (ok = other)",
            "ok.indexOf(x) !== -1 && ((ok = other), ok === other)",
            "ok.includes(x, (ok = other, 0))",
            "ok.includes(x) && (ok = other)",
            "ok.includes(x) && ((ok = other), ok === other)",
        ] {
            assert!(!run(decl, inner, test), "{inner} {test}");
        }
    }
    // Positive control: the clean array, not written.
    let clean = r#"const ok: string[] = ["material"];"#;
    assert!(run(clean, "", "ok.indexOf(x) !== -1"));
    assert!(run("", clean, "ok.includes(x)"));
}
