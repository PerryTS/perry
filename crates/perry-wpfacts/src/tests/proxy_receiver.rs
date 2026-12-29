//! LAYOUTALL19 s3: a Proxy as the Receiver of a computed `Reflect.get`
//! (ECMA-262 28.1.5: the Receiver only reaches target.[[Get]]) and as the
//! `this` of `Array.prototype.push` (23.1.3.23: each step one internal
//! method of the Proxy, its trap). Neither hands the Proxy to unknown code.

use super::*;

fn reached(facts: &ProgramFacts, key: &str) -> bool {
    facts
        .sites
        .iter()
        .any(|s| s.key == key && !s.receivers.is_empty() && s.verdict != Verdict::Dead)
}

#[test]
fn a_forwarding_get_trap_keeps_its_receiver_known() {
    let facts = facts(
        r#"
        const marks = { getterThis: 0, unrelated: 0 };
        const target = {
            get value() { marks.getterThis; return this; },
            get other() { marks.unrelated; return 0; }
        };
        const p = new Proxy(target, {
            get(t, key, receiver) { return Reflect.get(t, key, receiver); }
        });
        const seen = p.value;
        seen.probe;
    "#,
    );
    assert!(reached(&facts, "getterThis"));
    for site in &facts.sites {
        assert!(!site.top, "{site:?}");
    }
}

#[test]
fn push_on_a_proxy_runs_its_get_and_set_traps() {
    let facts = facts(
        r#"
        const marks = { lengthTrap: 0, setTrap: 0, hasTrap: 0 };
        const p = new Proxy({ length: 0 }, {
            get(t, key, receiver) { if (key === "length") marks.lengthTrap; return Reflect.get(t, key, receiver); },
            set(t, key, value, receiver) { marks.setTrap; return Reflect.set(t, key, value, receiver); },
            has(t, key) { marks.hasTrap; return key in t; }
        });
        const n = Array.prototype.push.call(p, 1);
        n.toFixed;
    "#,
    );
    assert!(reached(&facts, "lengthTrap"));
    assert!(reached(&facts, "setTrap"));
    // 23.1.3.23 runs no HasProperty.
    assert!(!reached(&facts, "hasTrap"));
    for site in &facts.sites {
        assert!(!site.top, "{site:?}");
    }
}

/// BOOLVAL `typeof key === "symbol"` (ECMA-262 13.5.3): a get trap runs per
/// key (rule PXGET), and its Symbol arm answers only the runs whose key may
/// be a Symbol. Node v26.12.1: `p.length` is the target's, `p[sym]` the
/// arm's object.
#[test]
fn a_get_traps_symbol_arm_answers_only_symbol_keys() {
    let facts = facts(
        r#"
        const fromArm = { armObject: 1 };
        const fromTarget = { targetObject: 1 };
        const sym = Symbol("emitting");
        const p = new Proxy({ length: fromTarget }, {
            get(t, key, receiver) {
                if (typeof key === "symbol") return fromArm;
                return Reflect.get(t, key, receiver);
            }
        });
        const bySymbol = p[sym];
        bySymbol.symbolRead;
        const byName = p.length;
        byName.lengthRead;
    "#,
    );
    let by_name = site(&facts, "lengthRead");
    assert_eq!(by_name.receiver_values.len(), 1, "{by_name:?}");
    let by_symbol = site(&facts, "symbolRead");
    assert!(!by_symbol.receiver_values.is_empty(), "{by_symbol:?}");
    for s in &facts.sites {
        assert!(!s.top, "{s:?}");
    }
}
