//! Rule HELD-POOL: the callbacks a pool of the runtime realm keeps
//! (`node:<module>:<what>`, `realm_manifest::runtime_pool`) run when a
//! native whose declaration calls the pool runs. Code the analysis does not
//! see runs such a native in two ways: it was handed the function (or a
//! function whose declared result holds it), or it holds the realm and
//! names it. Both are a call with unknown arguments of the native's own
//! declaration (`Model::unknown_native_call`): that states what reaches the
//! callbacks, and what unknown code registers beside them.
use super::*;
use crate::model::{Native, TokKind};
use perry_hir::realm_manifest::{held_stores, host_surface::operand_names, runtime_pool};
use std::collections::HashSet;

struct Pools {
    /// The declared natives that call, read or store into a runtime pool.
    direct: Vec<&'static str>,
    /// Those, and each native whose declaration names one of them (the
    /// function that makes the object holding it), transitively.
    reaching: HashSet<&'static str>,
}

fn pools() -> &'static Pools {
    static POOLS: OnceLock<Pools> = OnceLock::new();
    POOLS.get_or_init(|| {
        let declared = || crate::native_effects::realm().iter();
        let mut direct = Vec::new();
        for e in declared() {
            let mut uses = false;
            let mut key = |k: HeldKey<'_>| uses |= matches!(k, HeldKey::Pool(p) if runtime_pool(p));
            held_uses(e.effects, &mut key);
            held_stores(e.effects, &mut key);
            if uses {
                direct.push(e.name);
            }
        }
        let mut reaching: HashSet<&'static str> = direct.iter().copied().collect();
        loop {
            let before = reaching.len();
            for e in declared() {
                let mut names = false;
                operand_names(e.effects, &mut |n| names |= reaching.contains(n));
                if names {
                    reaching.insert(e.name);
                }
            }
            if reaching.len() == before {
                return Pools { direct, reaching };
            }
        }
    })
}

/// Does a call of the native `identity` reach a runtime pool, itself or
/// through a function its declared result holds?
pub(crate) fn reaches_pool(identity: &str) -> bool {
    pools().reaching.contains(identity)
}

/// The natives an object of the realm hands out by its declared properties
/// that reach a runtime pool (`node:diagnostics_channel`'s `channel`): code
/// that was given the object calls them.
pub(crate) fn holds_pool_natives(m: &Model, t: Tok) -> Vec<&'static str> {
    if m.held_pool_sabotage {
        return Vec::new();
    }
    let Some(shape) = m.native_shape(t) else {
        return Vec::new();
    };
    shape
        .properties
        .iter()
        .filter_map(|p| p.native.filter(|&n| reaches_pool(n)))
        .collect()
}

/// Code the analysis does not see holds the realm (it names a module with
/// `process.getBuiltinModule`), and the solve has a
/// runtime pool: it may name each native that uses one. Minted under a held
/// realm, the function value escapes (`Model::builtin_token_created`).
pub(crate) fn realm_reaches_pools(m: &mut Model) {
    if m.held_pool_sabotage || !m.realm_held || !m.host_pools.iter().any(|(p, _)| runtime_pool(p)) {
        return;
    }
    for &identity in &pools().direct {
        m.tok(TokKind::BuiltinFn(Native::Member {
            identity,
            holder: None,
        }));
    }
}

/// Is `label` (`[[held]]`) an internal slot a declaration hands to a
/// callback (`calls(.., args = [islot(result, held)])`)? Rule CHAN: such a
/// slot is the channel of the operations that store into it and run the
/// callback, so code that may run them on the object (`Model::escape`)
/// hands the callback what it likes.
pub(crate) fn callback_channel(label: &str) -> bool {
    static CHANNELS: OnceLock<std::collections::HashSet<String>> = OnceLock::new();
    fn slots(effects: &[RealmEffect], out: &mut std::collections::HashSet<String>) {
        for e in effects {
            match e {
                RealmEffect::Choose(block) | RealmEffect::When { effects: block, .. } => {
                    slots(block, out)
                }
                RealmEffect::Calls { args, .. } => {
                    for a in args.iter() {
                        if let RealmOperand::Slot(s) = a {
                            if let (Some(RealmSlotStep::Internal(k)), false) =
                                (s.steps.last(), set_data(s))
                            {
                                out.insert(format!("[[{k}]]"));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    CHANNELS
        .get_or_init(|| {
            let mut out = std::collections::HashSet::new();
            for e in crate::native_effects::realm() {
                slots(e.effects, &mut out);
            }
            out
        })
        .contains(label)
}
