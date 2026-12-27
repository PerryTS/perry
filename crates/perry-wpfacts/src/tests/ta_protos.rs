//! The prototypes a typed array is born with (`ta_protos`): a relink of one
//! takes the members past it away (R-RELINK-LOST), and a `subarray` view has
//! its receiver's kind only under the default species (R-TA-VIEW).
use super::*;

const KINDS: [&str; 12] = crate::builtins::TYPED_ARRAYS;

fn solve(src: &str) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    let cfg = FactsConfig {
        diagnostics: true,
        sabotage: std::env::var("PERRY_FACTS_SABOTAGE").ok(),
        ..FactsConfig::default()
    };
    crate::compute(&[(path, &hir)], &cfg)
}

/// Is the last read of `key` a NativeMember?
fn native(src: &str, key: &str) -> bool {
    let pf = solve(src);
    let last = pf
        .sites
        .iter()
        .filter(|s| s.key == key && !s.is_call)
        .max_by_key(|s| s.byte_offset)
        .unwrap_or_else(|| panic!("no read of {key} in {src}"));
    matches!(last.verdict, Verdict::NativeMember)
}

/// Is the value of the last `length` read proven to run no program code in
/// a conversion (its line of the quiet dump)?
fn length_value_quiet(src: &str) -> bool {
    let at = src.rfind(".length").expect("a length read");
    let pf = solve(src);
    let line = pf
        .rep_probe
        .iter()
        .filter(|l| l.contains("quiet kind=value") && l.contains("key=length"))
        .next_back()
        .unwrap_or_else(|| panic!("no quiet line for {at}"));
    line.contains("verdict=quiet")
}

/// Is the element read `v[0]` of the last line proven?
fn view_proven(src: &str) -> bool {
    let at = src.rfind("v[0]").expect("an element read") as u32 + 1;
    solve(src)
        .bindings_for("t.ts")
        .expect("module bindings")
        .ta_view_elements
        .contains(&at)
}

#[test]
fn a_relinked_kind_prototype_loses_the_intrinsic_members() {
    for k in KINDS {
        let read = |pre: &str, key: &str| {
            format!("{pre}\nconst t = new {k}(2);\nconst f: any = t.{key};\nconsole.log(f);\n")
        };
        for key in ["fill", "length", "byteLength"] {
            assert!(native(&read("", key), key), "{k}.{key}: unwritten");
            for given in ["{ extra: 1 }", "null", "Object.create(null)"] {
                let pre = format!("Object.setPrototypeOf({k}.prototype, {given});");
                assert!(!native(&read(&pre, key), key), "{k}.{key}: given {given}");
            }
        }
    }
}

#[test]
fn a_relink_of_another_kind_keeps_the_members() {
    for (other, k) in [
        ("Int8Array", "Float64Array"),
        ("Float64Array", "Uint8Array"),
    ] {
        let src = format!(
            "Object.setPrototypeOf({other}.prototype, {{ extra: 1 }});\nconst t = new {k}(2);\nconst f: any = t.fill;\nconsole.log(f);\n"
        );
        assert!(native(&src, "fill"), "{other} / {k}");
    }
}

#[test]
fn a_relinked_length_is_no_number() {
    for k in KINDS {
        let src = |pre: &str| {
            format!("{pre}\nconst t = new {k}(2);\nconst n: any = t.length;\nconsole.log(n + 1);\n")
        };
        assert!(length_value_quiet(&src("")), "{k}: unwritten");
        let pre = format!("Object.setPrototypeOf({k}.prototype, {{ length: \"abc\" }});");
        assert!(!length_value_quiet(&src(&pre)), "{k}: given a length");
        let pre = format!(
            "Object.setPrototypeOf(Object.getPrototypeOf({k}.prototype), {{ other: \"abc\" }});"
        );
        assert!(
            length_value_quiet(&src(&pre)),
            "{k}: %TypedArray% keeps its length"
        );
    }
}

#[test]
fn a_view_has_the_kind_of_its_species() {
    for k in ["Uint8Array", "Int16Array", "Float64Array"] {
        let src = |pre: &str, mid: &str| {
            format!(
                "{pre}\nconst a: any = new {k}(16);\n{mid}\nconst v = a.subarray(0, 1);\nconsole.log(v[0]);\n"
            )
        };
        assert!(view_proven(&src("", "")), "{k}: default species");
        for (pre, mid) in [
            ("", "a.constructor = Int32Array;".to_string()),
            ("", "a[process.argv[2]] = Int32Array;".to_string()),
            (
                "",
                "Object.defineProperty(a, \"constructor\", { value: Int32Array });".to_string(),
            ),
            (
                "",
                "Object.setPrototypeOf(a, Int32Array.prototype);".to_string(),
            ),
            (
                "",
                format!("({k}.prototype as any).constructor = Int32Array;"),
            ),
            (
                "",
                format!(
                    "Object.setPrototypeOf({k}.prototype, {{ x: 1 }}); delete ({k}.prototype as any).constructor;"
                ),
            ),
            (
                "",
                format!(
                    "Object.defineProperty({k}, Symbol.species, {{ get() {{ return Int32Array; }} }});"
                ),
            ),
            (
                "class S { static get [Symbol.species]() { return Int32Array; } }",
                "a.constructor = S;".to_string(),
            ),
        ] {
            assert!(!view_proven(&src(pre, &mid)), "{k}: {pre} {mid}");
        }
    }
}

#[test]
fn a_view_of_a_view_follows_the_species_too() {
    let src = |mid: &str| {
        format!(
            "const a = new Uint8Array(16);\nconst w: any = a.subarray(1);\n{mid}\nconst v = w.subarray(1);\nconsole.log(v[0]);\n"
        )
    };
    assert!(view_proven(&src("")));
    assert!(!view_proven(&src("w.constructor = Int32Array;")));
}

/// An instance of `class X extends K` (a class template, in no native
/// family): its chain is `X.prototype`, `K.prototype`, `%TypedArray%.prototype`.
fn subclass(k: &str, body: &str) -> String {
    format!("class Box {{ hit = \"h\"; }}\nclass X extends {k} {{}}\n{body}\n")
}

#[test]
fn a_subclass_instance_runs_a_method_written_on_its_chain() {
    for k in KINDS {
        for pre in [
            format!("({k}.prototype as any).fill = function (o: any) {{ return o.hit; }};"),
            format!(
                "(Object.getPrototypeOf({k}.prototype) as any).fill = function (o: any) {{ return o.hit; }};"
            ),
            "(X.prototype as any).fill = function (o: any) { return o.hit; };".to_string(),
            format!(
                "Object.setPrototypeOf({k}.prototype, {{ fill(o: any) {{ return o.hit; }} }});"
            ),
        ] {
            let pf = solve(&subclass(
                k,
                &format!("{pre}\nconst t: any = new X(2);\nconsole.log(t.fill(new Box()));"),
            ));
            let hit = pf.sites.iter().find(|s| s.key == "hit" && !s.is_call);
            assert!(
                hit.is_some_and(|s| s.top || s.receivers.iter().any(|r| r.contains("Box"))),
                "{k}: {pre}: {hit:?}"
            );
        }
    }
}

#[test]
fn a_subclass_instance_has_no_member_or_element_proof() {
    for k in KINDS {
        for key in ["length", "constructor", "fill"] {
            let src = subclass(
                k,
                &format!("const t = new X(2);\nconst n: any = t.{key};\nconsole.log(n);"),
            );
            assert!(!native(&src, key), "{k}.{key}");
        }
        let src = subclass(
            k,
            "const t = new X(16);\nconst v = t.subarray(0, 1);\nconsole.log(v[0]);",
        );
        assert!(!view_proven(&src), "{k}: the species is X");
    }
}

#[test]
fn a_subclass_length_on_a_relinked_chain_is_no_number() {
    for k in KINDS {
        let src = subclass(
            k,
            &format!(
                "Object.setPrototypeOf({k}.prototype, {{ length: \"abc\" }});\nconst t: any = new X(2);\nconst n: any = t.length;\nconsole.log(n + 1);"
            ),
        );
        assert!(!length_value_quiet(&src), "{k}");
    }
}
