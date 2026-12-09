//! NEXTTICK1: `process.nextTick` called as its function value (`const nt =
//! process.nextTick; nt(cb, x)`, `require("process").nextTick(cb, x)`; in
//! nextjs a computed method of tar's `V`) runs the native's contract
//! (perry-runtime process/tick_args.rs `js_process_next_tick`): the
//! callback is validated, queued with the trailing arguments and called
//! later with `this` undefined and exactly those arguments; the call
//! returns undefined, and a throw of the callback goes to the host, not to
//! the call. No unknown code, no ⊤ (the nextjs first ⊤ after EDGEGET1:
//! "result: argument of builtin Process.nextTick").

use super::*;
use crate::{Access, SiteFacts};

fn reads<'p>(pf: &'p ProgramFacts, key: &str) -> Vec<&'p SiteFacts> {
    pf.sites
        .iter()
        .filter(|s| s.key == key && !s.is_call && matches!(s.access, Access::Read))
        .collect()
}

/// (declaration, callee): the function value read into a binding, through
/// either module value, or called as a member of the `node:process` module.
const CALLS: [(&str, &str); 3] = [
    ("const nt = process.nextTick;", "nt"),
    ("const nt = require(\"process\").nextTick;", "nt"),
    ("", "require(\"node:process\").nextTick"),
];

/// The trailing arguments reach the callback's parameters, by position.
#[test]
fn the_callback_gets_the_trailing_arguments() {
    for (decl, call) in CALLS {
        let pf = facts(&format!(
            r#"
            class Inner {{ w: number; constructor() {{ this.w = 1; }} }}
            class Other {{ v: number; constructor() {{ this.v = 2; }} }}
            const a = new Other();
            const b = new Inner();
            {decl}
            {call}((x: any, y: any) => {{ console.log(x.v, y.w); }}, a, b);
        "#
        ));
        for (key, class) in [("v", "Other"), ("w", "Inner")] {
            for s in reads(&pf, key) {
                assert!(
                    !s.top
                        && s.receivers
                            .iter()
                            .all(|r| r.ends_with(&format!(":{class}"))),
                    "{call} {key}: {:?} top={}\n{}",
                    s.receivers,
                    s.top,
                    pf.dump_text()
                );
            }
        }
    }
}

/// The call returns undefined: a read of a key on its result is no ⊤.
#[test]
fn the_call_returns_undefined() {
    for (decl, call) in CALLS {
        let pf = facts(&format!(
            r#"
            {decl}
            const r: any = {call}(() => 0);
            console.log(r.q);
        "#
        ));
        for s in reads(&pf, "q") {
            assert!(
                !s.top && s.receivers.is_empty(),
                "{call}: {:?} top={}\n{}",
                s.receivers,
                s.top,
                pf.dump_text()
            );
        }
    }
}

/// A throw of the callback is reported to the host when the tick runs: the
/// `catch` around the call does not receive it.
#[test]
fn a_throw_of_the_callback_is_not_at_the_call() {
    for (decl, call) in CALLS {
        let pf = facts(&format!(
            r#"
            class Boom {{ z: number; constructor() {{ this.z = 3; }} }}
            {decl}
            try {{
                {call}(() => {{ throw new Boom(); }});
            }} catch (e: any) {{
                console.log(e.z);
            }}
        "#
        ));
        for s in reads(&pf, "z") {
            assert!(
                !s.top && !s.receivers.iter().any(|r| r.ends_with(":Boom")),
                "{call}: {:?} top={}\n{}",
                s.receivers,
                s.top,
                pf.dump_text()
            );
        }
    }
}
