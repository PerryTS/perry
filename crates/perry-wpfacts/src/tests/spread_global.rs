//! SPREAD-GLOBAL: a copy of the global object's own enumerable properties
//! (`{...globalThis}`, `Object.assign(t, globalThis)`; ECMA-262 7.3.25)
//! names every key it may take: the enumerable members the realm declares
//! on `%Global%` (a host-surface provider's among them), each what a program
//! read of it gives, and the program's own globals. No unknown value is
//! created (the Feather PerryCode round 39 first ⊤: "spread of an unmodeled
//! object" of the global object reached through a DI argument array).

use super::*;

const T_DOM: &str = include_str!("host_surface/t-dom.json");

/// The facts and every STOP block of a solve of `src`, with the test host
/// provider when `host`.
fn solve(src: &str, host: bool) -> (ProgramFacts, Vec<String>) {
    let mut cfg = FactsConfig::default();
    if host {
        cfg.host = Some(
            crate::host::load(&[("t-dom.json", T_DOM)], "macos").expect("the test provider loads"),
        );
    }
    cfg.max_work.get_or_insert(50_000_000);
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    crate::topstop::capture_on();
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    (pf, crate::topstop::take_captured())
}

/// The copy of the global object under each form, a program global and a
/// read of the copy under its key (no `console.log`: the test provider's
/// `console` escapes its arguments).
fn program(form: &str, key: &str) -> String {
    format!(
        r#"
class K {{ k: number = 1; }}
class H {{ v: any = 0; }}
const h = new H();
(globalThis as any).myGlobal = new K();
const g: any = globalThis;
const copy: any = {form};
h.v = copy.{key};
"#
    )
}

const FORMS: [&str; 2] = ["{ ...g }", "Object.assign({}, g)"];

/// The program's own global is copied under its key: the copy's read holds
/// the stored object, and nothing unknown, with and without a provider.
#[test]
fn spread_of_global_copies_program_global() {
    for host in [false, true] {
        for form in FORMS {
            let (pf, stops) = solve(&program(form, "myGlobal"), host);
            assert!(stops.is_empty(), "{form} host={host}: {stops:#?}");
            let v = &field(tmpl(&pf, "H"), "v").kind;
            assert!(!v.top, "{form} host={host}: {v:?}\n{}", pf.dump_text());
            assert!(
                v.objs.iter().any(|o| o.ends_with(":K") || o == "K"),
                "{form} host={host}: {v:?}\n{}",
                pf.dump_text()
            );
        }
    }
}

/// A provider's enumerable global (`document`: an accessor, attributes 6)
/// is read as `globalThis.document` is; a non-enumerable one (`Node`,
/// attributes 5) is not copied. Neither makes an unknown value.
#[test]
fn spread_of_provider_global_reads_declared_members() {
    for form in FORMS {
        let (pf, stops) = solve(&program(form, "document"), true);
        assert!(stops.is_empty(), "{form}: {stops:#?}");
        let v = &field(tmpl(&pf, "H"), "v").kind;
        assert!(
            !v.top && v.builtin_objs > 0,
            "{form}: {v:?}\n{}",
            pf.dump_text()
        );
        let (pf, stops) = solve(&program(form, "Node"), true);
        assert!(stops.is_empty(), "{form}: {stops:#?}");
        let v = &field(tmpl(&pf, "H"), "v").kind;
        assert!(
            !v.top && v.objs.is_empty() && v.builtin_objs == 0 && v.funcs == 0,
            "{form}: {v:?}\n{}",
            pf.dump_text()
        );
    }
}
