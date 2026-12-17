//! `v8.promiseHooks` holds the runtime's bound natives `createHook`, `onInit`,
//! `onBefore`, `onAfter` and `onSettled` (perry-runtime `v8.rs`); the realm
//! declared the namespace with only `__module__`, so a registration read
//! `undefined`, its callback never ran and its stop function was claimed
//! dead (DFREALM1).
use super::*;

/// A site some value reaches (or ⊤): it is not claimed dead.
fn reached(pf: &ProgramFacts, key: &str) -> bool {
    let s = site(pf, key);
    s.top || !s.receivers.is_empty()
}

/// A callback registered with `promiseHooks` may run (the host calls it
/// later), and the registration returns a function the program calls.
#[test]
fn promise_hooks_callbacks_run_and_stop_is_reached() {
    let pf = facts(
        r#"
        import { promiseHooks } from "node:v8";
        const stop: any = promiseHooks.onBefore((p: any) => { console.log(p.cc); });
        const created: any = promiseHooks.createHook({ init(p: any) { console.log(p.dd); } });
        console.log(stop.ee, created.ff);
        const plain = { zz: 1 };
        console.log(plain.zz);
    "#,
    );
    for key in ["cc", "dd", "ee", "ff"] {
        assert!(reached(&pf, key), "{key}\n{}", pf.dump_text());
    }
    // Negative control: an unrelated program object keeps its facts.
    assert!(!site(&pf, "zz").top, "{}", pf.dump_text());
}
