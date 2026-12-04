//! FINREG1: `new FinalizationRegistry(cb)` runs the registry's contract
//! (ECMA-262 26.2.1.1, 26.2.3.2, 9.13 CleanupFinalizationRegistry; perry
//! weakref.rs `js_finreg_register`, `queue_pending_finalization_callbacks_after_gc`):
//! the registry keeps the cleanup callback and every held value `register`
//! hands it; the host later calls the callback as a tick job with `this`
//! undefined and one held value, never a target or a token, and a throw of
//! it goes to the host, not to the construct. No unknown code, no ⊤ (the
//! nextjs first ⊤ after CLSANON1: "escape into unknown code:
//! FinalizationRegistry callback", React's taint registry).

use super::*;
use crate::{Access, SiteFacts};

fn reads<'p>(pf: &'p ProgramFacts, key: &str) -> Vec<&'p SiteFacts> {
    pf.sites
        .iter()
        .filter(|s| s.key == key && !s.is_call && matches!(s.access, Access::Read))
        .collect()
}

/// Every STOP block of a facts-only solve of `src`.
fn stop_blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

/// (registry declaration, registry expression at the `register` call): a
/// binding that holds the registry (the name fold), and a registry read
/// back from an array (an ordinary method call).
const REGS: [(&str, &str); 2] = [
    ("const fr: any = new FinalizationRegistry(CB);", "fr"),
    (
        "const regs: any[] = [new FinalizationRegistry(CB)];",
        "regs[0]",
    ),
];

/// The callback gets the held values, never the target nor the token.
#[test]
fn finreg1_the_callback_gets_the_held_values_only() {
    for (decl, reg) in REGS {
        let decl = decl.replace("CB", "(h: any) => { console.log(h.v); }");
        let pf = facts(&format!(
            r#"
            class Held {{ v: number; constructor() {{ this.v = 1; }} }}
            class Target {{ v: number; constructor() {{ this.v = 2; }} }}
            class Token {{ v: number; constructor() {{ this.v = 3; }} }}
            {decl}
            const t = new Target();
            {reg}.register(t, new Held(), new Token());
        "#
        ));
        let rs = reads(&pf, "v");
        assert!(!rs.is_empty(), "{reg}: no read\n{}", pf.dump_text());
        for s in rs {
            assert!(
                !s.top
                    && !s.receivers.is_empty()
                    && s.receivers.iter().all(|r| r.ends_with(":Held")),
                "{reg}: {:?} top={}\n{}",
                s.receivers,
                s.top,
                pf.dump_text()
            );
        }
    }
}

/// A throw of the callback is reported to the host when the cleanup job
/// runs: the `catch` around the construct and the `register` does not
/// receive it.
#[test]
fn finreg1_a_throw_of_the_callback_is_not_at_the_construct() {
    for (decl, reg) in REGS {
        let decl = decl.replace("CB", "() => { throw new Boom(); }");
        let pf = facts(&format!(
            r#"
            class Boom {{ z: number; constructor() {{ this.z = 3; }} }}
            try {{
                {decl}
                {reg}.register({{}}, 1);
            }} catch (e: any) {{
                console.log(e.z);
            }}
        "#
        ));
        for s in reads(&pf, "z") {
            assert!(
                !s.top && !s.receivers.iter().any(|r| r.ends_with(":Boom")),
                "{reg}: {:?} top={}\n{}",
                s.receivers,
                s.top,
                pf.dump_text()
            );
        }
    }
}

/// The nextjs shape (React's taint registry): a registry made only when the
/// global exists, its callback reading a Map by the held value, registered
/// behind a null test; and a registry never registered on. No STOP block.
#[test]
fn finreg1_taint_registry_no_top() {
    let b = stop_blocks(
        r#"
        const O: any = new Map();
        const D: any = "function" == typeof FinalizationRegistry
            ? new FinalizationRegistry(function (e: any) {
                const t = O.get(e);
                void 0 !== t && (1 === t.count ? O.delete(e) : t.count--);
            })
            : null;
        function taint(t: any, r: any) { O.set(r, { count: 1 }); D && D.register(t, r); }
        taint({}, "secret");
        (globalThis as any).FinalizationRegistry && new FinalizationRegistry((e: any) => {
            const t = e.deref();
            t && !t.locked && t.cancel("gone");
        });
    "#,
    );
    assert!(b.is_empty(), "STOP blocks:\n{}", b.join("\n"));
}

/// `new` of the FinalizationRegistry constructor reached as a value (pino's
/// thread-stream: `global.FinalizationRegistry || Fake`) runs the realm
/// declaration of the constructor (perry-runtime builtin_alias_construct.rs
/// calls `js_finreg_new`, the by-name factory): the registry keeps the
/// callback, which gets the held values `register` stores (and, as the
/// declaration reads the internal slot, `undefined` where none was stored),
/// never the target. No unknown constructor, no STOP block.
#[test]
fn finreg1_value_construct_runs_the_registry_contract() {
    let src = r#"
        class Held { v: number; constructor() { this.v = 1; } }
        class Target { v: number; constructor() { this.v = 2; } }
        class Fake { constructor(_f: any) {} register(_t: any, _h: any) {} }
        const FR: any = (process as any).env.NODE_V8_COVERAGE
            ? Fake
            : (globalThis as any).FinalizationRegistry || Fake;
        const fr: any = new FR((h: any) => { console.log(h.v); });
        fr.register(new Target(), new Held());
    "#;
    let b = stop_blocks(src);
    assert!(b.is_empty(), "STOP blocks:\n{}", b.join("\n"));
    let pf = facts(src);
    let rs = reads(&pf, "v");
    assert!(!rs.is_empty(), "no read\n{}", pf.dump_text());
    for s in rs {
        assert!(
            !s.top
                && s.receivers.iter().any(|r| r.ends_with(":Held"))
                && s.receivers
                    .iter()
                    .all(|r| r.ends_with(":Held") || r.starts_with("primitive:undefined")),
            "{:?} top={}\n{}",
            s.receivers,
            s.top,
            pf.dump_text()
        );
    }
}
