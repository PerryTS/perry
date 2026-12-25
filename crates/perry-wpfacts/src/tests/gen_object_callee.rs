//! A generator object is no callee body. The model's token of a generator
//! object is its step closure; the object itself is ordinary and has no
//! [[Call]] (ECMA-262 27.5, 27.6), so Call (7.3.13 step 2) throws a
//! TypeError. A call site whose callee set holds one names no body for it:
//! the site keeps the checked call, which throws.

use super::*;

fn dump_with(src: &str, sabotage: Option<&str>) -> String {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    perry_transform::transform_generators(&mut hir);
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    crate::compute(&[("t.ts".to_string(), &hir)], &cfg).dump_text()
}

/// The one call-site record of key `key` (`.()` is a plain call).
fn site(dump: &str, key: &str) -> String {
    let want = format!(" {key} call=1 ");
    let found: Vec<&str> = dump
        .lines()
        .filter(|l| l.starts_with("S ") && l.contains(&want))
        .collect();
    assert_eq!(found.len(), 1, "one `{key}` call site\n{dump}");
    found[0].to_string()
}

const NOT_A_FUNCTION: &str = "verdict=no:callee set holds a non-function value";

const SYNC: &str = "function* g(): any { yield 1; }\nconst it: any = g();\n";
const ASYNC: &str = "async function* g(): any { yield 1; }\nconst it: any = g();\n";

#[test]
fn a_direct_call_of_a_generator_object_names_no_body() {
    for head in [SYNC, ASYNC] {
        let src = format!("{head}try {{ it(); }} catch (e) {{ console.log(1); }}");
        let s = site(&dump_with(&src, None), ".()");
        assert!(
            s.contains("targets={}") && s.contains(NOT_A_FUNCTION),
            "{s}"
        );
    }
}

/// The negative control: the step closure was the site's one body, so the
/// call ran it straight with the generator object as its closure.
#[test]
fn without_the_arm_the_step_closure_was_the_sites_body() {
    for head in [SYNC, ASYNC] {
        let src = format!("{head}try {{ it(); }} catch (e) {{ console.log(1); }}");
        let s = site(&dump_with(&src, Some("gencallee")), ".()");
        assert!(s.contains("verdict=T0") && !s.contains("targets={}"), "{s}");
    }
}

#[test]
fn a_generator_object_beside_a_function_leaves_the_call_checked() {
    let src = format!(
        "{SYNC}function f(): any {{ return 1; }}\n\
         const x: any = process.argv.length > 2 ? it : f;\n\
         try {{ x(); }} catch (e) {{ console.log(1); }}"
    );
    let s = site(&dump_with(&src, None), ".()");
    assert!(
        s.contains("targets={}") && s.contains(NOT_A_FUNCTION),
        "{s}"
    );
}

#[test]
fn a_generator_object_under_a_key_is_no_method_body() {
    for head in [SYNC, ASYNC] {
        let src = format!(
            "{head}const box: any = {{ m: it }};\ntry {{ box.m(); }} catch (e) {{ console.log(1); }}"
        );
        let s = site(&dump_with(&src, None), ".m");
        assert!(s.contains("targets={}") && !s.contains("verdict=T0"), "{s}");
    }
}

/// A call of the generator FUNCTION keeps its body.
#[test]
fn the_generator_function_is_still_a_body() {
    let src = "function* g(): any { yield 1; }\nconst f: any = g;\nconsole.log(f().next().value);";
    let d = dump_with(src, None);
    let s = d
        .lines()
        .find(|l| l.starts_with("S ") && l.contains(" .() call=1 "))
        .unwrap_or_else(|| panic!("no plain call\n{d}"));
    assert!(s.contains("verdict=T0") && s.contains(":g"), "{s}");
}

fn closure_bodied_locals(src: &str, sabotage: Option<&str>) -> usize {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    perry_transform::transform_generators(&mut hir);
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    mb.locals
        .iter()
        .filter(|(_, b)| b.bodies.iter().any(|r| r.closure))
        .count()
}

/// A local that holds a generator object holds no body: the emitter calls
/// a local's bodies straight, without the callable test. (The step closure
/// is the program's only closure expression.)
#[test]
fn a_local_holding_a_generator_object_holds_no_body() {
    let src = format!("{SYNC}try {{ it(); }} catch (e) {{ console.log(1); }}");
    assert_eq!(closure_bodied_locals(&src, None), 0);
    assert!(closure_bodied_locals(&src, Some("gencallee")) > 0);
}
