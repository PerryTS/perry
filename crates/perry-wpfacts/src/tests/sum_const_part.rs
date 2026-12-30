//! Rule R-SUM-CONST-PART, ECMA-262 13.15.3 ApplyStringOrNumericBinaryOperator
//! step 1.d: a constant left operand and a constant part of the right one
//! give exactly their concatenation, also when the right operand has parts
//! that are no constant beside it (a function's text). three.js builds its
//! animation track names so (`targetNames[ j ] + '.' + PATH[ path ]`,
//! GLTFLoader) and reads the property name back with an end-anchored
//! pattern: the dot before the name has to stay in the text.
//! Controls: `PERRY_FACTS_SABOTAGE=sumconst` (the rule off) loses the names,
//! `sumconst-drop` (the pair names nothing) loses a key the program reads.
//!
//! The loop tests hold the bound: a sum that takes its own results as an
//! operand composes no constant of them again (rule M5b), on either side.
use super::*;

const TRACK: &str = r"/^((?:[^\[\]\.:\/]+[\/:])*)([^\[\]:\/]+)?(?:\.([^\[\]\.:\/]+)(?:\[(.+)\])?)?\.([^\[\]\.:\/]+)(?:\[(.+)\])?$/";
/// A right operand of one constant and a function (whose text is no
/// constant); of two names and whatever `Object.prototype` holds.
const ONE: &str = "(path === 'x' ? Object : 'scale')";
const TWO: &str = "P[path]";

/// The classes the read of `.p` sees under the control `sabotage`, and the
/// solve's work.
fn run(sabotage: Option<&str>, body: &str) -> (Vec<String>, u64) {
    let src = format!(
        "class A {{ p = 1; }}
         class S {{ p = 2; }}
         class Z {{ p = 3; }}
         class B {{ p = 4; }}
         class H {{
           position: any = new A(); scale: any = new S(); größe: any = new Z(); ctl: any = new B();
           ax: any = new A(); apple: any = new B();
         }}
         const h: any = new H();
         const P: any = {{ scale: 'scale', translation: 'position' }};
         const path: any = String(process.argv[2]);
         const raw: any = String(process.argv[3]);
         const many = process.argv.length;
         {body}"
    );
    let cfg = FactsConfig {
        sabotage: sabotage.map(Into::into),
        ..FactsConfig::default()
    };
    let pf = facts_with(&src, cfg);
    let mut r: Vec<String> = pf
        .sites
        .iter()
        .filter(|s| s.key == "p" && !s.is_call)
        .flat_map(|s| s.receivers.iter())
        .map(|r| r.rsplit(':').next().unwrap_or(r).to_string())
        .filter(|r| ["A", "S", "Z", "B"].contains(&r.as_str()))
        .collect();
    r.sort();
    r.dedup();
    (r, pf.stats.work)
}

/// `h[k]` where `k` is group `idx` of `re` on the text `name`.
fn captured(re: &str, idx: u32, name: &str) -> String {
    format!(
        "const m = {re}.exec({name});
         if (m !== null) {{ const x: any = h[m[{idx}]]; console.log(x.p); }}"
    )
}

fn track(sabotage: Option<&str>, name: &str) -> Vec<String> {
    run(sabotage, &captured(TRACK, 5, name)).0
}

// ---- loops: written first, the rule's one real risk ----

/// Loops whose sum takes its own results: on the right, on the left, through
/// two sums, a nested sum, a template, a field, and with several heads.
const LOOPS: &[(&str, &str)] = &[
    (
        "right",
        "let k: any = INIT; for (let i = 0; i < many; i++) k = 'a' + k;",
    ),
    (
        "left",
        "let k: any = 'x'; for (let i = 0; i < many; i++) k = k + INIT;",
    ),
    (
        "both",
        "let k: any = INIT; for (let i = 0; i < many; i++) k = 'a' + k + 'b';",
    ),
    (
        "self",
        "let k: any = 'x'; for (let i = 0; i < many; i++) k = k + (path ? k : Object);",
    ),
    (
        "two",
        "let k: any = INIT; let s: any = ''; for (let i = 0; i < many; i++) { s = 'a' + k; k = 'b' + s; }",
    ),
    (
        "nested",
        "let k: any = INIT; for (let i = 0; i < many; i++) k = 'a' + ('b' + k);",
    ),
    (
        "template",
        "let k: any = INIT; for (let i = 0; i < many; i++) k = `a${k}`;",
    ),
    (
        "field",
        "const f: any = { k: INIT }; for (let i = 0; i < many; i++) f.k = 'a' + f.k; const k: any = f.k;",
    ),
    (
        "heads",
        "let k: any = INIT; for (let i = 0; i < many; i++) k = (i % 3 === 0 ? 'a' : i % 3 === 1 ? 'b' : 'c') + k;",
    ),
    (
        "call",
        "function r(n: number): any { return n === 0 ? INIT : 'a' + r(n - 1); } const k: any = r(many);",
    ),
];

#[test]
fn loops_end_and_name_what_they_named() {
    for init in [
        "(path === 'q' ? Object : 'x')",
        "(path === 'q' ? Object : path === 'r' ? 'x' : 'scale')",
    ] {
        for (name, text) in LOOPS {
            let body = format!(
                "{} const x: any = h[k]; console.log(x.p);",
                text.replace("INIT", init)
            );
            let (off, w_off) = run(Some("sumconst"), &body);
            let (on, w_on) = run(None, &body);
            println!("LOOP {name} {init}: off {off:?} {w_off} on {on:?} {w_on}");
            assert_eq!(on, off, "{name} {init}");
            assert!(w_on <= w_off + w_off / 4, "{name} {init}: {w_off} {w_on}");
        }
    }
}

/// The names a loop really makes stay read: `ax`.
#[test]
fn loop_results_stay_named() {
    let body = "let k: any = (path === 'q' ? Object : 'x'); for (let i = 0; i < many; i++) k = 'a' + k; const x: any = h[k]; console.log(x.p);";
    let v = run(None, body).0;
    assert!(v.iter().any(|x| x == "A"), "{v:?}");
}

// ---- the names ----

#[test]
fn constant_beside_a_function_text_keeps_the_dot() {
    for (left, right, want) in [
        ("(path === 'q' ? undefined : undefined)", ONE, &["S"][..]),
        (
            "(path === 'q' ? undefined : undefined)",
            TWO,
            &["A", "S"][..],
        ),
        ("(path === 'k' ? 'a' : 'b.c')", TWO, &["A", "S"][..]),
        ("'a.'", ONE, &["S"][..]),
        ("'é'", ONE, &["S"][..]),
        ("'a'", "(path === 'x' ? Object : 'größe')", &["Z"][..]),
    ] {
        let name = format!("{left} + '.' + {right}");
        assert_eq!(track(None, &name), want, "{name}");
        // A template part is `"" + part` first: with an empty left text
        // the entry stays wide (the rule leaves it), so only that the
        // names are kept holds here.
        let name = format!("`${{{left}}}.${{{right}}}`");
        let v = track(None, &name);
        assert!(
            want.iter().all(|w| v.iter().any(|x| x == w)),
            "{name} {v:?}"
        );
    }
}

/// Negative control: without the rule the capture is any string.
#[test]
fn without_the_rule_the_capture_is_any_name() {
    let name = format!("(path === 'q' ? undefined : undefined) + '.' + {ONE}");
    let v = track(Some("sumconst"), &name);
    assert!(v.iter().any(|x| x == "B"), "{v:?}");
}

/// Wrong-fact control: the pair dropped, a name the program reads is lost.
#[test]
fn dropped_part_loses_a_name() {
    let name = format!("(path === 'q' ? undefined : undefined) + '.' + {ONE}");
    let v = track(Some("sumconst-drop"), &name);
    assert!(!v.iter().any(|x| x == "S"), "{v:?}");
}

// ---- what must stay any string ----

#[test]
fn unknown_middle_that_touches_the_tail_is_any_name() {
    for name in [
        format!("'a.' + raw + {ONE}"),
        "'a.' + (path === 'x' ? Object : raw)".to_string(),
        "'a' + '.' + raw".to_string(),
        format!("(path === 'k' ? 'a.' : raw) + {ONE}"),
    ] {
        let v = track(None, &name);
        assert!(v.iter().any(|x| x == "B"), "{name} {v:?}");
    }
}

/// An empty constant part is the left text alone, whose own tail counts.
#[test]
fn empty_part_leaves_the_left_text() {
    let v = track(None, "'a.scale' + (path === 'x' ? Object : '')");
    assert!(v.iter().any(|x| x == "S"), "{v:?}");
    let v = track(None, &format!("'a.' + '' + {ONE}"));
    assert_eq!(v, vec!["S"], "{v:?}");
    // An empty left text keeps its entry.
    let name = format!("'' + {ONE}");
    assert_eq!(track(None, &name), track(Some("sumconst"), &name));
}

/// Other flags, and a pattern whose end is free: the name the match really
/// captures is among the names read.
#[test]
fn other_patterns_keep_the_real_name() {
    let name = format!("'a' + '.' + {ONE}");
    for flag in ["g", "y", "u", "i", "gi", "s", "m"] {
        let v = run(None, &captured(&format!("{TRACK}{flag}"), 5, &name)).0;
        assert!(v.iter().any(|x| x == "S"), "{flag} {v:?}");
    }
    let v = run(None, &captured(r"/\.([^.]+)/", 1, &name)).0;
    assert!(v.iter().any(|x| x == "S"), "{v:?}");
}

/// The key itself, without a pattern: a constant names its one key.
#[test]
fn key_names_the_concatenation() {
    let v = run(None, "const k: any = 'sc' + (path === 'x' ? Object : 'ale'); const x: any = h[k]; console.log(x.p);").0;
    assert_eq!(v, vec!["S"], "{v:?}");
}
