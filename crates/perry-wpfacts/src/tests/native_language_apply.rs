//! Rule NL-APPLY: with the native-frontend host lowering, a member call
//! rooted at a host-realm value is `__perry_native_language.apply(recv,
//! key, [..args])`, the member call `recv[key](..args)`: the callee
//! receives the elements of the argument array, `this` is the receiver, and
//! nothing escapes into unknown code (feather-2e round 6 stop:
//! `new URL(".", globalThis.location.href).toString()`).

use super::*;

const T_DOM: &str = include_str!("host_surface/t-dom.json");

fn lower(src: &str) -> perry_hir::Module {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    assert!(
        format!("{hir:?}").contains("__perry_native_language"),
        "the fixture lowers through the apply helper"
    );
    hir
}

fn config() -> FactsConfig {
    let host =
        crate::host::load(&[("t-dom.json", T_DOM)], "macos").expect("the test provider loads");
    let mut cfg = FactsConfig {
        host: Some(host),
        ..FactsConfig::default()
    };
    cfg.max_work.get_or_insert(50_000_000);
    cfg
}

/// The stop's shape: a method of a constructed realm object called through
/// the helper, with no arguments. The stop names no apply argument.
#[test]
fn a_member_call_of_a_constructed_global_does_not_escape() {
    let hir = lower(
        "const base: any = { href: 'http://x/a/' };\nconst s = new URL('.', base.href).toString();\nconst n = s.length;\n",
    );
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &config());
    let blocks = crate::topstop::take_captured();
    assert!(
        !blocks.iter().any(|b| b.contains("__perry_native_language")),
        "{blocks:#?}"
    );
}

const SPREAD_CALL: &str = r#"
const o = { k: 1 };
const p = { k2: 2 };
(globalThis as any).go = function (this: any, x: any, y: any) { return x.k + y.k2 + this.k3; };
(globalThis as any).k3 = 3;
(globalThis as any).go(...[o], p);
const name: string = Math.random() > 2 ? 'go' : 'go';
(globalThis as any)[name](o, p);
"#;

/// A program function stored on the global object, called through the
/// helper with spread and plain arguments and under a key that is a value:
/// its parameters receive the arguments, its `this` the global object.
#[test]
fn a_global_function_called_through_the_helper_receives_its_arguments() {
    let hir = lower(SPREAD_CALL);
    crate::topstop::capture_on();
    let pf = compute(&[("t.ts".to_string(), &hir)], &config());
    let blocks = crate::topstop::take_captured();
    assert!(
        !blocks.iter().any(|b| b.contains("__perry_native_language")),
        "{blocks:#?}"
    );
    for k in ["k", "k2"] {
        let s = pf
            .sites
            .iter()
            .find(|s| s.key == k && !s.receivers.is_empty())
            .unwrap_or_else(|| panic!(".{k} has no receiver: {}", pf.dump_text()));
        assert!(!s.top, ".{k}: {}", pf.dump_text());
    }
}
