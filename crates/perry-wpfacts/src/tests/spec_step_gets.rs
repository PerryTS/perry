//! A [[Get]] a specification step performs is the program's Load of the key:
//! its getter runs. R-INST-PROTO: OrdinaryHasInstance step 4, `Get(C,
//! "prototype")` (ECMA-262 7.3.22). R-CONCAT-SPREADABLE: `concat`'s
//! `Get(E, @@isConcatSpreadable)` (23.1.3.2.1), and a spreadable argument's
//! `length` and index HasProperty (23.1.3.2 step 5.b).

use super::*;

/// Whether the solve of `step` enters the body of `hit`, which only the
/// getter (trap, `valueOf`) under test calls: a body it does not enter is
/// claimed inactive. `sabotage`: the negative control of the rule.
fn hit_runs(step: &str, sabotage: Option<&str>) -> bool {
    let src = format!("export {{}};\nfunction hit(): any {{ return 1; }}\n{step}");
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(pf.body_reach.complete, "activated");
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == "hit")
        .expect("hit")
        .id;
    pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id)
}

/// Pushes `what` unless `hit` runs with the rule and not without it.
fn check(bad: &mut Vec<String>, what: String, step: &str, knob: &str) {
    let (on, off) = (hit_runs(step, None), hit_runs(step, Some(knob)));
    if (on, off) != (true, false) {
        bad.push(format!("{what}: with the rule {on}, without {off}"));
    }
}

const GET: &str = r#"get() { hit(); return Object.prototype; }"#;

#[test]
fn instanceof_runs_the_getter_of_prototype() {
    let mut bad = Vec::new();
    for f in [
        "const f: any = () => 0;",
        "const f: any = ({ m() {} } as any).m;",
        "const f: any = async function () {};",
    ] {
        for test in [
            "console.log(({} as any) instanceof f);",
            "console.log((Function.prototype as any)[Symbol.hasInstance].call(f, {}));",
            "console.log(f[Symbol.hasInstance]({}));",
        ] {
            let step = format!("{f}\nObject.defineProperty(f, 'prototype', {{ {GET} }});\n{test}");
            check(&mut bad, format!("{f} {test}"), &step, "noinstproto");
        }
    }
    let inherited = r#"const f: any = () => 0;
Object.setPrototypeOf(f, { get prototype() { hit(); return Object.prototype; }, [Symbol.hasInstance]: Function.prototype[Symbol.hasInstance] });
console.log(({} as any) instanceof f);"#;
    check(&mut bad, "inherited".into(), inherited, "noinstproto");
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn a_prototype_getter_no_instanceof_reads_stays_inactive() {
    assert!(!hit_runs(
        &format!(
            "const f: any = () => 0;\nObject.defineProperty(f, 'prototype', {{ {GET} }});\nconsole.log(({{}} as any) instanceof Array);"
        ),
        None
    ));
}

#[test]
fn concat_reads_its_argument_as_the_program_does() {
    let mut bad = Vec::new();
    for (what, o) in [
        (
            "spreadable",
            r#"{ get [Symbol.isConcatSpreadable]() { hit(); return false; } }"#,
        ),
        (
            "length",
            r#"{ [Symbol.isConcatSpreadable]: true, 0: 5, get length() { hit(); return 1; } }"#,
        ),
        (
            "ToLength",
            r#"{ [Symbol.isConcatSpreadable]: true, 0: 5, length: { valueOf() { hit(); return 1; } } }"#,
        ),
        (
            "HasProperty",
            r#"new Proxy([5], { has(t: any, k: any) { hit(); return k in t; } })"#,
        ),
    ] {
        for call in [
            "([] as any[]).concat(o)",
            "[1].concat([2], o)",
            "([] as any[]).concat(...[o])",
            "Array.prototype.concat.call([1], o)",
        ] {
            let step = format!("const o: any = {o};\nconsole.log({call}.length);");
            check(&mut bad, format!("{what}: {call}"), &step, "noconcatget");
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
