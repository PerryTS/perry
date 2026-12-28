//! BIV (CHB §2): `NativeMember`, a member read or method call whose
//! receivers are all of one builtin family (primitive Strings, Array exotic
//! objects, collections of one kind) and whose key the family's intrinsic
//! chain defines, while no receiver holds the key as an own property and no
//! builtin prototype is written under the key (by the program, or by a
//! store into ⊤). Whole program and per unit; per unit is never stronger.
//!
//! The receivers are typed `any`, so the HIR keeps the generic read/call (a
//! typed receiver folds to an intrinsic op), and they are the function's own
//! values, so its unit holds them too. Every negative has its control: the
//! same function without the write is a NativeMember.
use super::*;

fn one(src: &str, units: bool) -> ProgramFacts {
    modules(&[("t", src)], units, &FactsConfig::default())
}

/// The verdicts of the sites of key `key` in module `mi` (`call`: method
/// calls, else reads), in source order.
fn verdicts_in(pf: &ProgramFacts, mi: u32, key: &str, call: bool) -> Vec<Verdict> {
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.module == mi && s.key == key && s.is_call == call)
        .collect();
    s.sort_by_key(|s| s.byte_offset);
    s.iter().map(|s| s.verdict.clone()).collect()
}

fn native(v: &[Verdict]) -> bool {
    !v.is_empty() && v.iter().all(|v| *v == Verdict::NativeMember)
}

fn none_native(v: &[Verdict]) -> bool {
    !v.is_empty() && v.iter().all(|v| matches!(v, Verdict::No(_)))
}

/// `function main() { <make> <write> return <use>; }`: the control (no
/// write) is a NativeMember, the negative is not.
fn control_and_negative(make: &str, write: &str, use_: &str, key: &str, foreign: bool) {
    for units in [false, true] {
        let src = |w: &str| {
            let program =
                format!("function main() {{ {make} {w} return {use_}; }}\nconsole.log(main());");
            if foreign { unseen(&program) } else { program }
        };
        let pf = facts_with(
            &src(""),
            FactsConfig {
                unit: units,
                ..FactsConfig::default()
            },
        );
        let v = verdicts_in(&pf, 0, key, true);
        assert!(
            native(&v),
            "control units={units} {}: {v:?}\n{}",
            src(""),
            pf.dump_text()
        );
        let pf = facts_with(
            &src(write),
            FactsConfig {
                unit: units,
                ..FactsConfig::default()
            },
        );
        let v = verdicts_in(&pf, 0, key, true);
        assert!(
            none_native(&v),
            "units={units} {}: {v:?}\n{}",
            src(write),
            pf.dump_text()
        );
    }
}

const POSITIVE: &str = r#"
    function main(i: number, x: number, k: string) {
        const s: any = process.argv.length > 0 ? "abc" : "de";
        const a: any = [1, 2, 3];
        const m: any = new Map();
        // `new Set()` with a known `Set` folds `st.has` to an intrinsic op.
        const S: any = Set;
        const st: any = new S();
        a.push(x);
        m.set(k, 1);
        st.add(x);
        return s.charAt(i) + s.slice(1) + s.length + a.slice(-8).join(",") + m.get(k) + m.size + st.has(x);
    }
    console.log(main(1, 4, "k"));
"#;

#[test]
fn builtin_members_of_each_family_are_native_members() {
    for units in [false, true] {
        let pf = one(POSITIVE, units);
        for (key, call) in [
            ("charAt", true),
            ("slice", true),
            ("push", true),
            ("join", true),
            ("set", true),
            ("get", true),
            ("size", false),
            ("add", true),
            ("has", true),
        ] {
            let v = verdicts_in(&pf, 0, key, call);
            assert!(
                native(&v),
                "units={units} .{key}: {v:?}\n{}",
                pf.dump_text()
            );
        }
        // `length` keeps its own verdict.
        let v = verdicts_in(&pf, 0, "length", false);
        assert!(v.contains(&Verdict::OwnLength), "units={units}: {v:?}");
        // The members a weak kind has.
        let pf = one(
            "function main(k: object) { const w: any = new WeakMap(); w.set(k, 1); return w.get(k); } console.log(main({}));",
            units,
        );
        let v = verdicts_in(&pf, 0, "get", true);
        assert!(native(&v), "units={units}: {v:?}");
    }
}

/// A generic site can have a decided outcome for each receiver kind
/// (R9READ6/R9READ10), or an unresolved arm. Exercise the single module
/// both as the whole program and as a unit with unknown code beside it.
fn check_generic(src: &str, key: &str, call: bool, unit: bool, per_kind: bool) {
    let pf = facts_with(
        src,
        FactsConfig {
            unit,
            ..FactsConfig::default()
        },
    );
    let v = verdicts_in(&pf, 0, key, call);
    if per_kind {
        assert_eq!(v, [Verdict::PerKind], "unit={unit} {src}");
    } else {
        assert!(
            matches!(v.as_slice(), [Verdict::No(_)]),
            "unit={unit} {src}: {v:?}"
        );
    }
}

/// Obligation 1: one family.
#[test]
fn a_receiver_of_two_families_is_no_native_member() {
    for (make, use_, key, per_kind) in [
        // A string or an array.
        (
            "const v: any = process.argv.length > 2 ? \"abc\" : [1, 2];",
            "v.slice(1)",
            "slice",
            false,
        ),
        // A Map or a Set (both define `has`).
        (
            "const v: any = process.argv.length > 2 ? new Map() : new Set();",
            "v.has(1)",
            "has",
            true,
        ),
    ] {
        for units in [false, true] {
            let src = format!("function main() {{ {make} return {use_}; }}\nconsole.log(main());");
            check_generic(&src, key, true, units, per_kind);
        }
    }
}

/// Obligation 2: the family's prototype defines the key, per collection kind.
#[test]
fn a_key_the_family_does_not_define_is_no_native_member() {
    for units in [false, true] {
        // A missing Array or String method is a TypeError arm when no
        // unseen unit can supply the missing member (R9READ10).
        for (make, use_, key, call, per_kind) in [
            ("const a: any = [1];", "a.foo()", "foo", true, !units),
            ("const s: any = new Set();", "s.get(1)", "get", true, false),
            ("const s: any = new Map();", "s.add(1)", "add", true, false),
            (
                "const w: any = new WeakMap();",
                "w.size",
                "size",
                false,
                false,
            ),
            (
                "const w: any = new WeakSet();",
                "w.clear()",
                "clear",
                true,
                false,
            ),
            ("const s: any = \"ab\";", "s.foo()", "foo", true, !units),
        ] {
            let src = format!("function main() {{ {make} return {use_}; }}\nconsole.log(main());");
            check_generic(&src, key, call, units, per_kind);
        }
    }
}

/// Obligation 3: no receiver holds the key as an own property.
#[test]
fn an_own_key_on_a_receiver_is_no_native_member() {
    let arr = "const a: any = [1];";
    let map = "const a: any = new Map();";
    for (make, write, use_, key) in [
        // A named own key.
        (arr, "a.push = (x: number) => x;", "a.push(2)", "push"),
        (map, "a.get = (k: number) => k;", "a.get(1)", "get"),
        // A computed key that may be a name.
        (arr, "a[process.argv[2]] = 1;", "a.push(2)", "push"),
        (map, "a[process.argv[2]] = 1;", "a.get(1)", "get"),
        // `__proto__` and a prototype set.
        (
            arr,
            "a.__proto__ = { push() { return 0; } };",
            "a.push(2)",
            "push",
        ),
        (
            map,
            "a.__proto__ = { get() { return 0; } };",
            "a.get(1)",
            "get",
        ),
        (
            arr,
            "Object.setPrototypeOf(a, { push() { return 0; } });",
            "a.push(2)",
            "push",
        ),
        (
            map,
            "Object.setPrototypeOf(a, { get() { return 0; } });",
            "a.get(1)",
            "get",
        ),
        (
            arr,
            "(Reflect as any)[String(process.argv[2])](a, { push() { return 0; } });",
            "a.push(2)",
            "push",
        ),
    ] {
        control_and_negative(make, write, use_, key, false);
    }
    // A computed call can hand the intrinsic Map to a realm global.
    // Once unseen code runs, even the global constructor can be replaced.
    let handoff = "(globalThis as any)[process.argv[2]](a);";
    control_and_negative(map, handoff, "a.get(1)", "get", false);
    // Rule G is the whole-program import rule (Gen::unit_boundary
    // supplies the other-unit contract in a unit solve).
    for write in ["", handoff] {
        let src = unseen(&format!(
            "function main() {{ {map} {write} return a.get(1); }} console.log(main());"
        ));
        let pf = facts(&src);
        let sites: Vec<_> = pf
            .sites
            .iter()
            .filter(|s| s.module == 0 && s.is_call && s.key == "get")
            .collect();
        assert!(
            matches!(sites.as_slice(), [site] if site.top && matches!(site.verdict, Verdict::No(_))),
            "{src}: {:?}",
            verdicts_in(&pf, 0, "get", true)
        );
    }
    let src = unseen(&format!(
        "function main() {{ {map} {handoff} return a.get(1); }} console.log(main());"
    ));
    let pf = facts_with(
        &src,
        FactsConfig {
            unit: true,
            ..FactsConfig::default()
        },
    );
    assert!(matches!(
        verdicts_in(&pf, 0, "get", true).as_slice(),
        [Verdict::No(_)]
    ));
    for (make, write, use_, key) in [
        // Handed to unknown code, which may write any key.
        (
            arr,
            "(globalThis as any)[process.argv[2]](a);",
            "a.push(2)",
            "push",
        ),
        // ToString of the computed global key.
        (
            arr,
            "(globalThis as any)[String(process.argv[2])](a);",
            "a.push(2)",
            "push",
        ),
    ] {
        control_and_negative(make, write, use_, key, true);
    }
}

/// Obligation 4 (c): a program write onto the family's prototype, in this
/// module or in another one (per unit: another unit's write).
#[test]
fn a_program_write_onto_a_builtin_prototype_is_no_native_member() {
    let user = "export function run() { const a: any = [1, 2]; return a.indexOf(0); }";
    for units in [false, true] {
        let alone = modules(
            &[
                ("main", "import { run } from \"./u\";\nconsole.log(run());"),
                ("u", user),
            ],
            units,
            &FactsConfig::default(),
        );
        let v = verdicts_in(&alone, 1, "indexOf", true);
        assert!(
            native(&v),
            "control units={units}: {v:?}\n{}",
            alone.dump_text()
        );
        for write in [
            "(Array.prototype as any).indexOf = function () { return 7; };",
            "(Object.prototype as any).indexOf = function () { return 7; };",
            "(Array.prototype as any)[process.argv[2]] = 1;",
        ] {
            // The same module.
            let pf = one(&format!("{write}\n{user}\nconsole.log(run());"), units);
            let v = verdicts_in(&pf, 0, "indexOf", true);
            // DEC 250: the lock refuses each write (a member replace, an
            // `Object.prototype` add): the read stays the builtin.
            // The same locked native member is final in both modes.
            assert!(native(&v), "units={units} {write}: {v:?}");
            // Another module.
            let pf = modules(
                &[
                    (
                        "main",
                        &format!("import {{ run }} from \"./u\";\n{write}\nconsole.log(run());"),
                    ),
                    ("u", user),
                ],
                units,
                &FactsConfig::default(),
            );
            let v = verdicts_in(&pf, 1, "indexOf", true);
            assert!(
                native(&v),
                "units={units} other module {write}: {v:?}\n{}",
                pf.dump_text()
            );
        }
        // A write under another key keeps it.
        let pf = one(
            &format!("(Array.prototype as any).other = 1;\n{user}\nconsole.log(run());"),
            units,
        );
        let v = verdicts_in(&pf, 0, "indexOf", true);
        assert!(native(&v), "units={units}: {v:?}");
    }
}

/// Obligation 4 (d) under DEC 250: a store into ⊤ may write a builtin
/// prototype, but never a member the image gives a locked one (`indexOf`
/// of String.prototype and Array.prototype): both sites stay NativeMember,
/// and the array is handed to no unknown code. (Before the solver read the
/// lock, both lost the proof.)
#[test]
fn a_store_into_top_writes_no_locked_native_member() {
    for units in [false, true] {
        for store in ["ext.indexOf = 1;", "ext[process.argv[3]] = 1;"] {
            let src = |s: &str| {
                format!(
                    r#"
                    const ext: any = (globalThis as any)[process.argv[2]];
                    {s}
                    function main() {{
                        const s: any = process.argv.length > 0 ? "ab" : "c";
                        const a: any = [1, 2];
                        return s.indexOf("b") + a.indexOf(0);
                    }}
                    console.log(main());
                "#
                )
            };
            let pf = one(&src(""), units);
            let v = verdicts_in(&pf, 0, "indexOf", true);
            assert!(native(&v), "control units={units}: {v:?}");
            let pf = one(&src(store), units);
            let v = verdicts_in(&pf, 0, "indexOf", true);
            assert!(native(&v), "units={units} {store}: {v:?}");
        }
    }
}

/// E23: an accessor on `Object.prototype` is a program-wide kill, but not
/// of a final read (DEC 250): `Array.prototype.indexOf` is an image member
/// the runtime lock never lets be replaced, and the lookup finds it before
/// `Object.prototype`, so the accessor changes no `a.indexOf`. An add on
/// `Object.prototype` (`zz`) is refused (the define throws a TypeError);
/// `constructor` is exempt from the lock and the accessor is installed.
#[test]
fn an_object_prototype_accessor_is_no_native_member() {
    for units in [false, true] {
        for (define, kill) in [
            ("", false),
            (
                r#"Object.defineProperty(Object.prototype, "zz", { get() { return 1; } });"#,
                true,
            ),
            (
                r#"Object.defineProperty(Object.prototype, "constructor", { get() { return 1; } });"#,
                true,
            ),
        ] {
            let pf = one(
                &format!(
                    r#"
                {define}
                class P {{ x = 1; }}
                const p = new P();
                function main() {{ const a: any = [1, 2]; return a.indexOf(0); }}
                console.log(main(), p.x);
            "#
                ),
                units,
            );
            let v = verdicts_in(&pf, 0, "indexOf", true);
            assert!(native(&v), "units={units} {define}: {v:?}");
            let e = tmpl(&pf, "P").escape.clone();
            assert_eq!(e.is_some(), kill, "units={units} {define}: {e:?}");
            if kill && !units {
                assert!(e.unwrap().contains("E23"), "units={units} {define}");
            }
        }
    }
}

/// (e) Interpreted code: the verdict stands behind the guard word, as T0's.
#[test]
fn interpreted_code_guards_a_native_member() {
    let cfg = FactsConfig {
        dynamic_code: Some("test-interpreter".into()),
        ..FactsConfig::default()
    };
    for units in [false, true] {
        let pf = modules(
            &[(
                "t",
                r#"
                new Function(process.argv[2])();
                function main() { const a: any = [1, 2]; return a.indexOf(0); }
                console.log(main());
            "#,
            )],
            units,
            &cfg,
        );
        assert!(pf.interp.is_some(), "units={units}");
        let v = verdicts_in(&pf, 0, "indexOf", true);
        assert!(native(&v), "units={units}: {v:?}");
    }
}

/// Per unit never stronger than whole. Values another unit made (a
/// parameter of an exported function) are NativeMember whole only.
#[test]
fn per_unit_is_never_stronger_than_whole() {
    let srcs = [
        POSITIVE,
        "function f(v: any) { return v.slice(1) + v.join(\",\"); } console.log(f([1, 2, 3]));",
        "function main() { const a: any = [1]; a.push = (x: number) => x; return a.push(2); } console.log(main());",
        "(Array.prototype as any).indexOf = function () { return 7; }; function main() { const a: any = [1]; return a.indexOf(0); } console.log(main());",
    ];
    for src in srcs {
        let w = one(src, false);
        let u = one(src, true);
        for s in u
            .sites
            .iter()
            .filter(|s| s.verdict == Verdict::NativeMember)
        {
            let whole = w.sites.iter().find(|x| {
                x.module == s.module
                    && x.byte_offset == s.byte_offset
                    && x.key == s.key
                    && x.is_call == s.is_call
            });
            assert!(
                whole.is_some_and(|x| x.verdict == Verdict::NativeMember),
                "{src}: .{} per unit NativeMember, whole {:?}",
                s.key,
                whole.map(|x| &x.verdict)
            );
        }
    }
    // The parameter case: proven whole.
    let w = one(
        "function f(v: any) { return v.slice(1) + v.join(\",\"); } console.log(f([1, 2, 3]));",
        false,
    );
    assert!(
        native(&verdicts_in(&w, 0, "join", true)),
        "{}",
        w.dump_text()
    );
}

/// A RegExp object's `test` and `exec` (chess app.ts:151
/// `/^[a-h][1-8]$/.test(verb)`): the methods the solve's RegExp call model
/// describes (`regexp_described`) are its intrinsic members. A literal and
/// a constructed RegExp alike.
#[test]
fn a_regexp_method_call_is_a_native_member() {
    let src = r#"
        function main(v: string) {
            const r: any = /^[a-h][1-8]$/;
            const q: any = new RegExp(v);
            return r.test(v) && /^a+$/.test(v) && q.exec(v) !== null;
        }
        console.log(main("e2"));
    "#;
    for units in [false, true] {
        let pf = one(src, units);
        for key in ["test", "exec"] {
            let v = verdicts_in(&pf, 0, key, true);
            assert!(native(&v), "units={units} {key}: {v:?}\n{}", pf.dump_text());
        }
    }
}

/// A RegExp's key the solve does not describe, and a receiver that may be
/// a RegExp or another family.
#[test]
fn a_regexp_key_not_described_or_a_mixed_receiver_is_no_native_member() {
    for units in [false, true] {
        for (make, use_, key, per_kind) in [
            ("const r: any = /a/;", "r.toString()", "toString", false),
            ("const r: any = /a/;", "r.foo()", "foo", false),
            (
                "const r: any = process.argv.length > 2 ? /a/ : \"a\";",
                "r.test(\"a\")",
                "test",
                !units,
            ),
            (
                "const r: any = process.argv.length > 2 ? /a/ : new Set();",
                "r.test(\"a\")",
                "test",
                false,
            ),
        ] {
            let src = format!("function main() {{ {make} return {use_}; }}\nconsole.log(main());");
            check_generic(&src, key, true, units, per_kind);
        }
    }
}

/// A RegExp's own `test`, its prototype replaced,
/// or the RegExp handed to unknown code: its `.test` is no
/// NativeMember; the same function without the write is one. (A write to
/// `RegExp.prototype` is not here: it is sealed, see the next test.)
#[test]
fn an_own_key_or_escape_write_on_a_regexp_is_no_native_member() {
    let make = "const r: any = /a/;";
    for write in [
        "r.test = (s: string) => true;",
        "r[process.argv[2]] = 1;",
        "r.__proto__ = { test() { return false; } };",
        "Object.setPrototypeOf(r, { test() { return false; } });",
        "Object.defineProperty(r, \"test\", { get() { return () => false; } });",
    ] {
        control_and_negative(make, write, "r.test(\"a\")", "test", false);
    }
    control_and_negative(
        make,
        "(globalThis as any)[process.argv[2]](r);",
        "r.test(\"a\")",
        "test",
        true,
    );
}

/// `RegExp.prototype` is sealed (DEC 250, rt/lock.ts): `RegExp.prototype.test = f`
/// throws, so `.test` of a regexp stays an image member.
#[test]
fn a_sealed_regexp_prototype_write_keeps_the_native_member() {
    // `Object.prototype.test = f` is shadowed by the own `RegExp.prototype.test`.
    for w in ["RegExp", "Object"] {
        for units in [false, true] {
            let src = &format!(
                "function main() {{ const r: any = /a/; ({w}.prototype as any).test = function () {{ return false; }}; return r.test(\"a\"); }}\nconsole.log(main());"
            );
            let pf = one(src, units);
            let v = verdicts_in(&pf, 0, "test", true);
            assert!(native(&v), "units={units}: {v:?}\n{}", pf.dump_text());
        }
    }
}

/// A Buffer method `Buffer.prototype` owns (`readInt32BE`, `readUInt8`) is
/// a NativeMember until a write may reach it: onto `Buffer.prototype` by
/// name, under any key, through the prototype read off a buffer, an own
/// property of the receiver, or unknown code. Whole-program solve only.
#[test]
fn a_buffer_reader_is_a_native_member_until_buffer_prototype_is_written() {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Scope {
        Program,
        Lexical,
        Global,
    }
    use Scope::*;

    for key in ["readInt32BE", "readUInt8"] {
        for (write, scope) in [
            (
                format!("(Buffer.prototype as any).{key} = function () {{ return 7; }};"),
                Program,
            ),
            (
                format!("Object.assign(Buffer.prototype, {{ {key}() {{ return 7; }} }});"),
                Program,
            ),
            (
                "(Buffer.prototype as any)[process.argv[2]] = () => 7;".to_string(),
                Program,
            ),
            (
                "(Object.getPrototypeOf(Buffer.alloc(1)) as any)[process.argv[2]] = () => 7;"
                    .to_string(),
                Program,
            ),
            (format!("(b as any).{key} = () => 7;"), Program),
            (
                "(b as any)[process.argv[2]] = () => 7;".to_string(),
                Program,
            ),
            ("eval(process.argv[2]);".to_string(), Lexical),
            ("(0, eval)(process.argv[2]);".to_string(), Global),
            ("new Function(process.argv[2])();".to_string(), Global),
        ] {
            for unit in [false, true] {
                let src = |w: &str| {
                    format!(
                        "function main() {{ const b = Buffer.alloc(8); {w} return b.{key}(0); }}\nconsole.log(main());"
                    )
                };
                let cfg = FactsConfig {
                    unit,
                    ..FactsConfig::default()
                };
                let control = verdicts_in(&facts_with(&src(""), cfg.clone()), 0, key, true);
                if unit {
                    assert!(
                        matches!(control.as_slice(), [Verdict::No(_)]),
                        "{key}: {control:?}"
                    );
                } else {
                    assert_eq!(control, [Verdict::NativeMember], "{key}");
                }
                let cfg = FactsConfig {
                    dynamic_code: (scope != Program).then(|| "E14 test: dynamic code".into()),
                    ..cfg
                };
                let pf = facts_with(&src(&write), cfg);
                if scope != Program {
                    assert!(pf.interp.is_some(), "unit={unit} {write}");
                }
                let v = verdicts_in(&pf, 0, key, true);
                // Only direct eval reaches the local b. Interpreted code
                // writes no intrinsic prototype member (INTERP PREMISE).
                if !unit && scope == Global {
                    assert_eq!(v, [Verdict::NativeMember], "{write}");
                } else {
                    assert!(
                        matches!(v.as_slice(), [Verdict::No(_)]),
                        "unit={unit} {write}: {v:?}"
                    );
                }
            }
        }
    }
}

fn modules(mods: &[(&str, &str)], per_unit: bool, cfg: &FactsConfig) -> ProgramFacts {
    let hirs: Vec<(String, perry_hir::Module)> = mods
        .iter()
        .map(|(name, src)| {
            let path = format!("{name}.ts");
            let module = perry_parser::parse_typescript(src, &path).expect("parses");
            let mut hir = perry_hir::lower_module(&module, name, &path).expect("lowers");
            for imp in &mut hir.imports {
                if let Some(n) = imp.source.strip_prefix("./") {
                    imp.resolved_path = Some(format!("{n}.ts"));
                }
            }
            (path, hir)
        })
        .collect();
    let list: Vec<(String, &perry_hir::Module)> =
        hirs.iter().map(|(p, h)| (p.clone(), h)).collect();
    match per_unit {
        true => crate::compute(&list, cfg),
        false => crate::compute(&list, cfg),
    }
}

#[test]
fn a_computed_own_store_shadows_only_a_member_its_key_can_name() {
    for (birth, key, call) in [
        ("new Map()", "get", "o.get(1)"),
        ("/a/", "test", "o.test('a')"),
    ] {
        for (write, shadows) in [
            ("o[process.argv[2]] = 1;", true),
            ("other[process.argv[2]] = 1;", false),
            ("o['other_' + process.argv[2]] = 1;", false),
            ("o[Math.random()] = 1;", false),
            ("o[Symbol()] = 1;", false),
        ] {
            let src = format!(
                "function main() {{ const o: any = {birth}; const other: any = {birth}; {write} return {call}; }} console.log(main());"
            );
            let pf = facts(&src);
            let v = verdicts_in(&pf, 0, key, true);
            if shadows {
                assert!(matches!(v.as_slice(), [Verdict::No(_)]), "{src}: {v:?}");
            } else {
                assert_eq!(v, [Verdict::NativeMember], "{src}");
            }
        }
    }
}

#[test]
fn a_getter_only_member_refuses_set_but_an_own_definition_shadows_it() {
    for (write, shadows) in [
        ("o[process.argv[2]] = 1;", false),
        ("Object.defineProperty(o, 'size', { value: 1 });", true),
    ] {
        let src = format!(
            "function main() {{ const o: any = new Map(); {write} return o.size; }} console.log(main());"
        );
        let v = verdicts_in(&facts(&src), 0, "size", false);
        if shadows {
            assert!(matches!(v.as_slice(), [Verdict::No(_)]), "{src}: {v:?}");
        } else {
            assert_eq!(v, [Verdict::NativeMember], "{src}");
        }
    }
}

/// UNRES-IMPORT has no module body. NativeRust binds a runtime
/// implementation, and a call can expose only the values passed to it.
#[test]
fn import_only_preserves_the_map_until_a_foreign_call_receives_it() {
    // The WebSocket handle has native dispatch without a namespace object.
    // The loader has no script to run in either native case.
    for (specifier, native_rust) in [
        ("__websocket__", true),
        ("@parcel/watcher", true),
        ("missing-fixture-package", false),
    ] {
        for (handoff, call) in [(false, ""), (true, "take(a);")] {
            let src = format!(
                "import '{specifier}'; declare function take(x: any): void;
                function main() {{ const a: any = new Map(); {call} return a.get(1); }}
                console.log(main());"
            );
            let ast = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
            let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
            let import = hir.imports.iter().find(|i| i.source == specifier).unwrap();
            assert_eq!(import.is_native, native_rust, "{specifier}");
            assert!(!import.type_only && !import.runtime_erased, "{specifier}");
            assert!(import.resolved_path.is_none(), "{specifier}");
            if native_rust {
                assert_eq!(import.module_kind, perry_hir::ModuleKind::NativeRust);
            }
            for unit in [false, true] {
                let cfg = FactsConfig {
                    unit,
                    max_work: Some(50_000_000),
                    ..FactsConfig::default()
                };
                let pf = compute(&[("t.ts".into(), &hir)], &cfg);
                let mut sites = pf
                    .sites
                    .iter()
                    .filter(|s| s.module == 0 && s.is_call && s.key == "get");
                let site = sites.next().expect("map call site");
                assert!(sites.next().is_none(), "{specifier}, unit={unit}");
                assert!(
                    !site.top,
                    "{specifier}, unit={unit}, handoff={handoff}: {site:?}"
                );
                if handoff {
                    assert!(
                        matches!(site.verdict, Verdict::No(_)),
                        "{specifier}, unit={unit}: {site:?}"
                    );
                } else {
                    assert_eq!(
                        site.verdict,
                        Verdict::NativeMember,
                        "{specifier}, unit={unit}"
                    );
                }
            }
        }
    }
}

/// DVINLINE1: a DataView accessor call (`getUint32`, `setFloat64`) whose
/// receivers are all DataView births is a NativeMember until a write may
/// reach the key: onto `DataView.prototype` by name or under any key,
/// through the prototype read off a view, `Object.prototype` under any key,
/// or an own property of the receiver. Whole-program solve only; another
/// family beside the view and a method no accessor names are none.
#[test]
fn a_dataview_accessor_is_a_native_member_until_its_key_may_be_written() {
    for (key, call) in [
        ("getUint32", "v.getUint32(0, true)"),
        ("setFloat64", "v.setFloat64(0, 1.5)"),
    ] {
        let src = |w: &str| {
            format!(
                "function main() {{ const v = new DataView(new ArrayBuffer(8)); {w} return {call}; }}\nconsole.log(main());"
            )
        };
        for unit in [false, true] {
            let cfg = FactsConfig {
                unit,
                ..FactsConfig::default()
            };
            let pf = facts_with(&src(""), cfg.clone());
            let control = verdicts_in(&pf, 0, key, true);
            if unit {
                assert!(
                    matches!(control.as_slice(), [Verdict::No(_)]),
                    "{key}: {control:?}"
                );
            } else {
                assert_eq!(
                    control,
                    [Verdict::NativeMember],
                    "{key}\n{}",
                    pf.dump_text()
                );
            }
        }
        for write in [
            format!("(DataView.prototype as any).{key} = function () {{ return 7; }};"),
            format!("Object.assign(DataView.prototype, {{ {key}() {{ return 7; }} }});"),
            "(DataView.prototype as any)[process.argv[2]] = () => 7;".to_string(),
            "(Object.getPrototypeOf(new DataView(new ArrayBuffer(1))) as any)[process.argv[2]] = () => 7;"
                .to_string(),
            format!("Object.defineProperty(DataView.prototype, \"{key}\", {{ value: () => 7 }});"),
            "(Object.prototype as any)[process.argv[2]] = () => 7;".to_string(),
            format!("(v as any).{key} = () => 7;"),
            "(v as any)[process.argv[2]] = () => 7;".to_string(),
        ] {
            let pf = facts_with(&src(&write), FactsConfig::default());
            let v = verdicts_in(&pf, 0, key, true);
            assert!(matches!(v.as_slice(), [Verdict::No(_)]), "{write}: {v:?}");
        }
    }
    // A receiver that may be another family is none.
    let mixed = "function main(i: number) { const v: any = i > 0 ? new DataView(new ArrayBuffer(8)) : new Uint8Array(8); return v.getUint32(0); }\nconsole.log(main(process.argv.length));";
    let v = verdicts_in(
        &facts_with(mixed, FactsConfig::default()),
        0,
        "getUint32",
        true,
    );
    assert!(matches!(v.as_slice(), [Verdict::No(_)]), "mixed: {v:?}");
    // A DataView member that is no accessor keeps its other reason.
    let other = "function main() { const v: any = new DataView(new ArrayBuffer(8)); return v.toString(); }\nconsole.log(main());";
    let v = verdicts_in(
        &facts_with(other, FactsConfig::default()),
        0,
        "toString",
        true,
    );
    assert!(!v.contains(&Verdict::NativeMember), "toString: {v:?}");
}

/// R-NULLISH-FAMILY: `null`/`undefined` beside DataView or typed-array
/// objects is a TypeError arm of the NativeMember (7.3.2 GetV, 7.1.18
/// ToObject throw before any lookup). Another object beside them, an own
/// key, the Buffer family, a typed-array method call or unit mode keep the
/// site unproven.
#[test]
fn nullish_beside_a_dataview_or_typed_array_is_its_typeerror_arm() {
    let site = |src: &str, key: &str, call: bool, unit: bool| {
        let cfg = FactsConfig {
            unit,
            ..FactsConfig::default()
        };
        let pf = facts_with(src, cfg);
        let s = pf
            .sites
            .iter()
            .filter(|s| s.module == 0 && s.key == key && s.is_call == call)
            .min_by_key(|s| s.byte_offset)
            .unwrap_or_else(|| panic!("{key}: no site\n{}", pf.dump_text()))
            .clone();
        (s.verdict, s.receivers)
    };
    let prog = |make: &str, use_: &str| {
        format!(
            "function main(i: number) {{ {make} return {use_}; }}\nconsole.log(main(process.argv.length));"
        )
    };
    let dv = "new DataView(new ArrayBuffer(8))";
    for (nn, arm) in [
        ("null", "primitive:null (TypeError)"),
        ("undefined", "primitive:undefined (TypeError)"),
    ] {
        for (make, use_, key, call) in [
            (
                format!("const v: any = i > 5 ? {nn} : {dv};"),
                "v.getUint32(0)",
                "getUint32",
                true,
            ),
            (
                format!("const v: any = i > 5 ? {nn} : {dv};"),
                "v.setUint32(0, 7)",
                "setUint32",
                true,
            ),
            (
                format!("const a: any = i > 5 ? {nn} : new Uint8Array(4);"),
                "a.length",
                "length",
                false,
            ),
            (
                format!("const a: any = i > 5 ? {nn} : new Float64Array(4);"),
                "a.byteOffset",
                "byteOffset",
                false,
            ),
        ] {
            let src = prog(&make, use_);
            let (v, r) = site(&src, key, call, false);
            assert_eq!(v, Verdict::NativeMember, "{src}: {r:?}");
            assert!(r.iter().any(|r| r == arm), "{src}: {r:?}");
            assert!(
                r.iter().any(|r| !r.ends_with("(TypeError)")),
                "{src}: {r:?}"
            );
            // Unit mode never proves a DataView/typed-array member beside nullish.
            if call {
                let (v, _) = site(&src, key, call, true);
                assert!(matches!(v, Verdict::No(_)), "unit {src}: {v:?}");
            }
        }
    }
    for (make, use_, key, call) in [
        // Another object beside the family.
        (
            format!(
                "class Fake {{ getUint32(o: number) {{ return o; }} }} const v: any = i > 6 ? new Fake() : i > 5 ? null : {dv};"
            ),
            "v.getUint32(0)",
            "getUint32",
            true,
        ),
        // An own key on the view.
        (
            format!("const v: any = i > 5 ? null : {dv}; if (v) v.getUint32 = () => 99;"),
            "v.getUint32(0)",
            "getUint32",
            true,
        ),
        // Buffer is out of scope.
        (
            "const b: any = i > 5 ? null : Buffer.alloc(4);".to_string(),
            "b.readUInt8(0)",
            "readUInt8",
            true,
        ),
        // An Array or a String beside the typed array.
        (
            "const a: any = i > 6 ? [1] : i > 5 ? undefined : new Uint8Array(4);".to_string(),
            "a.length",
            "length",
            false,
        ),
        (
            "const a: any = i > 6 ? \"ab\" : i > 5 ? undefined : new Uint8Array(4);".to_string(),
            "a.length",
            "length",
            false,
        ),
        // A typed-array method call stays out of the rule.
        (
            "const a: any = i > 5 ? null : new Uint8Array(4);".to_string(),
            "a.subarray(1)",
            "subarray",
            true,
        ),
    ] {
        let src = prog(&make, use_);
        let (v, r) = site(&src, key, call, false);
        assert_ne!(v, Verdict::NativeMember, "{src}: {r:?}");
    }
}
