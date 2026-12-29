//! LEDGER: every unproven site names the first unknown value on its proof
//! path from a closed list, and the dump has one record per HIR site.
use super::*;

fn diag() -> FactsConfig {
    FactsConfig {
        diagnostics: true,
        ..Default::default()
    }
}

fn whole(src: &str) -> ProgramFacts {
    facts_with(src, diag())
}

/// The cause names of every site record of `kind` with `key`, in every
/// analysis unit.
fn causes(pf: &ProgramFacts, kind: &str, key: &str) -> Vec<String> {
    let want = format!(
        "\"kind\":{},\"key\":{}",
        crate::diagnostics::quote(kind),
        crate::diagnostics::quote(key)
    );
    let mut out = Vec::new();
    for (_, lines) in &pf.diagnostics {
        for l in lines
            .iter()
            .filter(|l| l.contains("\"record\":\"site\"") && l.contains(&want))
        {
            let Some(at) = l.find("\"causes\":[") else {
                continue;
            };
            let rest = &l[at + 10..];
            let list = &rest[..rest.find(']').unwrap_or(0)];
            for part in list.split("\"cause\":\"").skip(1) {
                out.push(part[..part.find('"').unwrap()].to_string());
            }
        }
    }
    out
}

fn completeness(pf: &ProgramFacts) -> Vec<String> {
    pf.diagnostics
        .iter()
        .filter(|(u, _)| u == "<census>")
        .flat_map(|(_, l)| l.iter().filter(|l| l.contains("\"completeness\"")).cloned())
        .collect()
}

/// Every seed text (`add_top` / `top_val` / `let why`) and escape reason
/// (`reason`) in the crate names a cause: a new origin without a named
/// member fails here instead of reaching a dump as `unclassified`.
#[test]
fn every_seed_text_has_a_cause() {
    fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != "tests") {
                    files(&p, out);
                }
            } else if p.extension().is_some_and(|x| x == "rs")
                && !p.ends_with("tests.rs")
                && !p.ends_with("ledger.rs")
            {
                out.push(p);
            }
        }
    }
    // The first string literal opening within `window` bytes of `at`.
    fn literal(s: &str, at: usize, window: usize) -> Option<String> {
        let end = (at + window).min(s.len());
        let q = at + s.get(at..end)?.find('"')?;
        let rest = &s[q + 1..];
        let close = rest.find('"')?;
        Some(rest[..close].to_string())
    }
    // `{..}` placeholders stand for one word.
    fn filled(lit: &str) -> String {
        let mut out = String::new();
        let mut depth = 0;
        for c in lit.chars() {
            match c {
                '{' => {
                    depth += 1;
                    if depth == 1 {
                        out.push('x');
                    }
                }
                '}' => depth -= 1,
                c if depth == 0 => out.push(c),
                _ => {}
            }
        }
        out
    }
    let mut paths = Vec::new();
    files(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut paths,
    );
    let mut checked = 0;
    let mut missing = Vec::new();
    for p in paths {
        let s = std::fs::read_to_string(&p).unwrap();
        let mut seeds = Vec::new();
        let mut reasons = Vec::new();
        for (needle, window, reason) in [
            ("add_top(", 160, false),
            ("top_val(", 60, false),
            ("let why = ", 120, false),
            ("reason(\"", 10, true),
            ("to_sink(", 120, true),
            ("unknown_method(", 40, true),
            ("reason(&format!(\"", 24, true),
        ] {
            for (at, _) in s.match_indices(needle) {
                if needle == "add_top(" && s[..at].ends_with("fn ") {
                    continue;
                }
                if let Some(l) = literal(&s, at, window) {
                    if reason {
                        reasons.push(l)
                    } else {
                        seeds.push(l)
                    }
                }
            }
        }
        for lit in seeds {
            // `{} ...`, `{:?}`: a text built around another seed's reason
            // or value (the `unksrc` diagnostics), checked as itself.
            if lit.starts_with('{') && !lit.starts_with("{UNMODELED_OPERAND}") {
                continue;
            }
            // Verdict texts (`escape: {e}`) are checked by the verdict test.
            if ["escape: ", "hard: ", "chain: "]
                .iter()
                .any(|p| lit.starts_with(p))
            {
                continue;
            }
            let f = filled(&lit.replace("{UNMODELED_OPERAND}", crate::gen_expr::UNMODELED_OPERAND));
            checked += 1;
            let ok = match f.split_once(": ") {
                // `<what>: {why}`: the why is an escape reason (below).
                Some((what, "x")) => crate::ledger::head(what).is_some(),
                _ => crate::ledger::classify(&f).is_some(),
            };
            if !ok {
                missing.push(format!("{}: seed {lit:?}", p.display()));
            }
        }
        for lit in reasons {
            checked += 1;
            if crate::ledger::route(&filled(&lit)).is_none() {
                missing.push(format!("{}: reason {lit:?}", p.display()));
            }
        }
    }
    assert!(checked > 200, "the scan found only {checked} texts");
    assert!(
        missing.is_empty(),
        "texts without a cause:\n{}",
        missing.join("\n")
    );
}

/// The files that hold the legacy verdict reasons: `derive.rs` and the
/// modules split out of it.
const VERDICT_REASON_FILES: &[&str] = &[
    "src/derive.rs",
    "src/derive/lookup.rs",
    "src/derive/callee.rs",
    "src/derive/absence/chain.rs",
    "src/derive/absence/json.rs",
    "src/derive/absence/own_data.rs",
    "src/derive/absence/family.rs",
    "src/derive/site/facts.rs",
    "src/derive/site/build.rs",
    "src/derive/site/lengths.rs",
    "src/derive/site/judge.rs",
    "src/derive/site/accessor.rs",
    "src/derive/store/judge.rs",
    "src/derive/store/sets.rs",
    "src/derive/store/targets.rs",
    "src/derive/template/facts.rs",
    "src/derive/template/statics.rs",
    "src/derive/template/chain.rs",
    "src/derive/template/order.rs",
    "src/derive/template/build.rs",
    "src/derive/template/fields.rs",
];

/// Every legacy verdict reason of `derive.rs` names a cause.
#[test]
fn every_verdict_reason_has_a_cause() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let s: String = VERDICT_REASON_FILES
        .iter()
        .map(|f| std::fs::read_to_string(dir.join(f)).unwrap())
        .collect();
    let mut n = 0;
    for (at, _) in s.match_indices("\"") {
        let rest = &s[at + 1..];
        let Some(close) = rest.find('"') else {
            continue;
        };
        let lit = &rest[..close];
        // Every literal a verdict or a lookup failure is built from.
        let before = &s[..at];
        // An intrinsic-callee verdict (`IntrinsicCallee::No`, dump line
        // `I ... no <why>`) is not a site verdict: the ledger does not
        // classify it.
        let built = ["Err(", "No(", "Err(format!(", "No(format!("]
            .iter()
            .any(|p| before.ends_with(p))
            && !before.ends_with("IntrinsicCallee::No(format!(")
            && !before.ends_with("IntrinsicCallee::No(");
        let reason = built
            || [
                "receiver ",
                "dead site",
                "escape: ",
                "hard: ",
                "chain: ",
                "slots ",
                "key not",
                "accessor key",
                "primitive receiver",
                "callee set holds",
                "not a constant static",
            ]
            .iter()
            .any(|p| lit.starts_with(p));
        if !reason {
            continue;
        }
        // A composite whose cause is its parts' (`store: {w}`,
        // `{why} (escape: {e})`): the parts are literals checked here on
        // their own.
        if lit.strip_prefix("store: ").unwrap_or(lit).starts_with('{') {
            continue;
        }
        n += 1;
        let v = Verdict::No(lit.replace("{e}", "passed to a call of an unknown function value"));
        assert!(
            !matches!(crate::ledger::verdict_cause(&v), Some(Err(_))),
            "verdict reason without a cause: {lit:?}"
        );
    }
    assert!(n >= 12, "found only {n} verdict reasons");
}

macro_rules! cause_test {
    (unseen $name:ident, $cause:literal, $kind:literal, $key:literal, $src:expr_2021) => {
        // The program loads an unseen module: `hostFn` is its function.
        cause_test!($name, $cause, $kind, $key, &unseen($src));
    };
    ($name:ident, $cause:literal, $kind:literal, $key:literal, $src:expr_2021) => {
        #[test]
        fn $name() {
            let pf = whole($src);
            let got = causes(&pf, $kind, $key);
            assert!(
                got.iter().any(|c| c == $cause),
                "{} not in {:?}",
                $cause,
                got
            );
        }
    };
}

/// A legacy verdict names the failed obligation (its operands are known).
macro_rules! verdict_test {
    ($name:ident, $cause:ident, $key:literal, $src:expr_2021) => {
        #[test]
        fn $name() {
            let pf = whole($src);
            let got: Vec<_> = pf
                .sites
                .iter()
                .filter(|s| s.key == $key)
                .map(|s| crate::ledger::verdict_cause(&s.verdict))
                .collect();
            assert!(
                got.iter()
                    .any(|c| matches!(c, Some(Ok(crate::ledger::Unknown::$cause)))),
                "{} not in {:?}",
                stringify!($cause),
                got
            );
        }
    };
}

cause_test!(
    unseen escaped_parameter,
    "escaped-parameter",
    "property",
    "x",
    r#"
        declare function external(x?: unknown): any;const g: any = external(); g(function (o: any) { return o.x; });"#
);
cause_test!(
    unseen escaped_this,
    "escaped-this",
    "property",
    "y",
    // A function handed to unknown code: its `this` is ⊤.
    r#"
        declare function external(x?: unknown): any;const g: any = external(); g(function (this: any) { return this.y; });"#
);
cause_test!(
    unseen intrinsic_prototype_top_store,
    // Owner 12-03: an any-key store `[g()] = v` no longer writes a builtin
    // prototype; a defineProperty under an unknown key still does.
    "intrinsic-prototype-top-store",
    "property",
    "q",
    r#"
        declare function external(x?: unknown): any;const g: any = external(); Object.defineProperty(Array.prototype, g(), { value: { q: 1 } }); const m: any = ([1] as any).zz; console.log(m.q);"#
);
/// A read on a ⊤ receiver names the receiver's own root, even when a key
/// written onto a builtin prototype through ⊤ is also a member the primitive
/// chain would answer: the token loop (⊤ first) runs before the primitive load.
#[test]
fn top_receiver_read_keeps_the_receivers_root() {
    // r is top (an unknown call) or a string; r.q is read after a key was
    // written onto String.prototype through top, and its result is the
    // receiver of .z.
    let pf = whole(&unseen(
        r#"
        declare function external(x?: unknown): any;const g: any = external(); (String.prototype as any)[g()] = g(); const r: any = Math.random() > 0.5 ? g() : "s"; console.log(r.q.z);"#,
    ));
    let got = causes(&pf, "property", "z");
    assert!(
        got.iter().any(|c| c == "external-input"),
        "external-input not in {got:?}"
    );
    assert!(
        !got.iter().any(|c| c == "intrinsic-prototype-top-store"),
        "receiver root booked to the prototype store: {got:?}"
    );
}

cause_test!(
    opaque_builtin,
    "opaque-builtin",
    "property",
    "a",
    r#"const c: any = structuredClone({ a: 1 }); console.log(c.a);"#
);
// The seed of an accessor under a computed key names the computed-key cause.
// Its one seed left is such an accessor on `Object.prototype` (DECISIONS
// 242(1), `objproto_any_accessor`), which reaches a read only through a key
// the receiver may not own (derive), no site cause of its own. (Was a class
// getter under a computed key, `p.v.w`: EDGEGET1 CLS-ACC-ANY installs it on
// its prototype, it runs with its receivers and its result is what the read
// gets, no ⊤. Before that `globalThis[g()].w`: R-GLOBAL.)
#[test]
fn computed_key() {
    assert_eq!(
        crate::ledger::classify("accessor under a computed key").map(|u| u.name()),
        Some("computed-key")
    );
}
cause_test!(
    unseen escaped_object_field,
    "escaped-object-field",
    "property",
    "b",
    r#"
        declare function external(x?: unknown): any;const g: any = external(); const o = { a: { b: 1 } }; g(o); console.log(o.a.b);"#
);
cause_test!(
    external_input,
    "external-input",
    "property",
    "x",
    r#"process.stdin.on("data", function (h: any) { return h.x; });"#
);
cause_test!(
    unmodeled_construct,
    "unmodeled-construct",
    "property",
    "x",
    r#"function F(this: any) { return (new.target as any).x; } new (F as any)();"#
);
cause_test!(
    no_values,
    "no-values",
    "property",
    "z",
    r#"const g: any = JSON.parse("0"); const r = g(); console.log(r.z);"#
);
cause_test!(
    unseen unknown_accessor_function,
    "unknown-accessor-function",
    "property",
    "x",
    r#"
        declare function external(x?: unknown): any;const g: any = external(); const o: any = {}; Object.defineProperty(o, "p", { get: g }); console.log(o.p.x);"#
);
// E9: `Proxy.revocable`'s target is reached only through traps, so its
// fields are written by code the proxy runs. (`new Proxy(t, h)` is now
// ProxyCreate, #16058: its traps are solved calls, and with a ⊤ handler the
// read root is the unknown value, `external-input`.)
cause_test!(
    reflective_operation,
    "reflective-operation",
    "property",
    "b",
    r#"const t = { a: { b: 1 } }; Proxy.revocable(t, {}); console.log(t.a.b);"#
);

verdict_test!(
    polymorphic_beyond_set,
    PolymorphicBeyondSet,
    "x",
    // A read over receivers whose `x` slots differ is now `OwnDataOrAbsent`
    // (each receiver's own data value); a store into them still needs one
    // slot (`store: slots differ across the receiver set`).
    r#"class A { y = 1; x = 2; } class B { x = 3; } const o: any = Math.random() > 0.5 ? new A() : new B(); o.x = 5;"#
);
verdict_test!(
    primitive_receiver,
    PrimitiveReceiver,
    "x",
    // `a[0].x` of an empty array now Throws (the hole reads `undefined`).
    r#"const s: any = Symbol("s"); console.log(s.x);"#
);
verdict_test!(
    non_function_callee,
    NonFunctionCallee,
    "m",
    r#"const o: any = { m: 1 }; o.m();"#
);
verdict_test!(
    hard_layout,
    HardLayout,
    "y",
    r#"const o: any = { x: 1, y: 2 }; Object.freeze(o); console.log(o.y);"#
);
verdict_test!(
    accessor_key,
    AccessorKey,
    "x",
    // A class getter read is now `AccessorGet` (a direct call of the one
    // getter); a literal's getter still answers E25.
    r#"const o = { get x() { return 1; } }; console.log(o.x);"#
);
verdict_test!(
    builtin_receiver,
    BuiltinReceiver,
    "q",
    r#"function* f() {} console.log((f as any).q);"#
);
verdict_test!(
    receiver_not_a_layout,
    ReceiverNotALayout,
    "q",
    // A `JSON.parse` result is now a proven layout; a Map is a builtin
    // object the facts do not describe as one.
    r#"console.log((new Map() as any).q);"#
);

// Interpreted code: `Function.call` runs the Function constructor (E14).
// A spread may be the runtime's depd shape, which makes a function also
// without an interpreter (`builtins::function_ctor_runs_code`).
cause_test!(
    dynamic_code,
    "dynamic-code",
    "property",
    "x",
    r#"const p = ["return 1"]; const r: any = (Function as any).call(null, ...p); console.log(r.x);"#
);

/// B-codes mark a typed array hard, and a typed array is no fact unit, so
/// no site's first unknown value is a B-code; the escape texts still name
/// their member.
#[test]
fn buffer_aliasing() {
    use crate::ledger::{Unknown, classify};
    assert_eq!(
        classify("field of escaped array: B1 typed array over a shared buffer"),
        Some(Unknown::BufferAliasing)
    );
    assert_eq!(
        classify("B2 buffer transfer/resize"),
        Some(Unknown::BufferAliasing)
    );
}

/// One record per HIR site: the census of a program with every site kind
/// accounts for each, and no recorded site is outside the HIR.
#[test]
fn every_hir_site_has_one_record() {
    let pf = whole(
        r#"class A { x = 1; m() { return this.x; } }
        const a = new A(); const o: any = { k: 1 }; const arr = [1, 2];
        function put(t: any, j: any, v: any) { t[j] = v; } put(o, "j", 1); o.k = a.m(); o.k++; arr[1]++;
        const f = (v: any) => v.k; console.log(f(o), new (A as any)(), [...arr].length);"#,
    );
    let lines = completeness(&pf);
    let strays: Vec<_> = pf
        .diagnostics
        .iter()
        .flat_map(|(_, l)| l.iter().filter(|l| l.contains("\"stray\"")))
        .collect();
    assert!(strays.is_empty(), "{strays:?}");
    assert!(
        lines.iter().any(|l| l.contains("\"recordedNotInHir\":0")),
        "{lines:?}"
    );
    for l in lines.iter().filter(|l| l.contains("\"hir\":")) {
        let num = |k: &str| {
            let at = l.find(&format!("\"{k}\":")).unwrap() + k.len() + 3;
            l[at..]
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .unwrap()
                .parse::<u64>()
                .unwrap()
        };
        assert_eq!(
            num("hir"),
            num("recorded") + num("recordedThroughCopy") + num("calleeOfCall") + num("unrecorded"),
            "{l}"
        );
        assert_eq!(num("unrecorded"), 0, "{l}");
    }
    for kind in [
        "\"kind\":\"write\"",
        "\"kind\":\"update\"",
        "\"kind\":\"element-update\"",
    ] {
        assert!(
            lines.iter().any(|l| l.contains(kind)),
            "no {kind} sites: {lines:?}"
        );
    }
}

/// The closed list of reasons a published value contract is unknown
/// (`ValueContract::unknown_because` / `unknown_for`, dump field `why`).
/// Empty: the per-unit mode and its value-contract publication were retired
/// (26b8c7112d removed every `unknown_because` / `unknown_for` site), so no
/// source gives such a reason; the scan below keeps a new one from appearing
/// unnamed.
const UNKNOWN_WHY: &[&str] = &[];

/// Every reason a source file gives (`unknown_because("..")`,
/// `unknown_for("..")`, an `if` choosing between two literals) is in the
/// closed list, and every member of the list is given somewhere.
#[test]
fn every_unknown_reason_is_named() {
    fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != "tests") {
                    files(&p, out);
                }
            } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("tests.rs") {
                out.push(p);
            }
        }
    }
    let mut paths = Vec::new();
    files(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut paths,
    );
    let mut given = std::collections::BTreeSet::new();
    for p in paths {
        let s = std::fs::read_to_string(&p).unwrap();
        for needle in ["unknown_because(", "unknown_for(", "let because = "] {
            for (at, _) in s.match_indices(needle) {
                // The literals up to the end of the statement or call.
                let end = (at + 1500).min(s.len());
                let end = s[at..end].find(';').map_or(end, |e| at + e);
                let line = &s[at + needle.len()..end];
                for (i, part) in line.split('"').enumerate() {
                    if i % 2 == 1 && part.chars().all(|c| c.is_ascii_lowercase() || c == '-') {
                        if needle == "let because = " && !UNKNOWN_WHY.contains(&part) {
                            continue; // another variable
                        }
                        given.insert(part.to_string());
                    }
                }
            }
        }
    }
    for g in &given {
        assert!(UNKNOWN_WHY.contains(&g.as_str()), "unnamed reason {g}");
    }
    for w in UNKNOWN_WHY {
        assert!(given.contains(*w), "reason {w} is given nowhere");
    }
}
