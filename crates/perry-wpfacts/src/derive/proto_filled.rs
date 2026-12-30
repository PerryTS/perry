//! Rule R-PROTO-FILLED after the solve: which steps of the private windows
//! (`gen::proto_filled`) do what the scan reads in them.

use super::lookup::{store_creates, window_globals_own};
use super::*;
use crate::r#gen::proto_filled::{Step, sabotage};

/// Each window, step by step up to the first that may run code with F or its
/// prototype object p at hand, or may not make its key: `Model::filled_keys`
/// gets the keys p has whenever a read can go through it, and
/// `Model::filled_accessors` the accessor halves and `Model::dead_protos` the
/// functions whose p a literal replaced.
pub(super) fn settle_windows(m: &mut Model) {
    m.filled_keys.clear();
    m.filled_accessors.clear();
    m.dead_protos.clear();
    let windows = std::mem::take(&mut m.proto_windows);
    if windows.is_empty() {
        return;
    }
    let mut fns: FxHashMap<(u32, u32), Vec<FnIdx>> = FxHashMap::default();
    for (f, fi) in m.funcs.iter().enumerate() {
        fns.entry((fi.module, fi.func_id))
            .or_default()
            .push(f as FnIdx);
    }
    let (set_keys, member) = (!sabotage("setkeys"), !sabotage("member"));
    for w in &windows {
        for &f in fns.get(&(w.module, w.func)).into_iter().flatten() {
            let Some(&tm) = m.fn_inst.get(&f) else {
                continue;
            };
            let Some(&p) = m.tok_index.get(&TokKind::Proto(tm)) else {
                continue;
            };
            if !m.makes_constructor(f) {
                continue;
            }
            // 10.2.5 MakeConstructor: p's first own key, there from its birth.
            // A store of it replaces the value.
            m.filled_keys
                .extend(m.atom_index.get("constructor").map(|&a| (tm, a)));
            let ft = m.funcs[f as usize].token;
            for s in &w.steps {
                match s {
                    Step::Store { key, on_fn, own } => {
                        let Some(&a) = m.atom_index.get(key.as_str()) else {
                            break;
                        };
                        let o = if *on_fn { ft } else { p };
                        if set_keys && !store_creates(m, o, a, *on_fn) {
                            break;
                        }
                        if *own && !on_fn {
                            m.filled_keys.insert((tm, a));
                        }
                    }
                    Step::Define { member: name } => {
                        if member && !realm_define(m, name) {
                            break;
                        }
                    }
                    Step::Replaced => {
                        m.dead_protos.insert(tm);
                    }
                    Step::Accessor { key, setter } => {
                        if let Some(&a) = m.atom_index.get(key.as_str()) {
                            m.filled_accessors.insert((tm, a, *setter));
                        }
                    }
                }
            }
        }
    }
    m.proto_windows = windows;
}

/// `Object.<name>(o, d)` is the realm's function (20.1.2.3, 20.1.2.4), on
/// either arm of its namespace pair, and the fields it reads of a descriptor
/// (6.2.6.5) run no accessor of `Object.prototype`.
fn realm_define(m: &Model, name: &str) -> bool {
    let atom = |k: &str| m.atom_index.get(k).copied();
    let op = m.tok_index.get(&TokKind::ObjectProto).copied();
    let globals: Vec<Atom> = atom("Object").into_iter().collect();
    super::callee::namespace_member_written(m, BuiltinNs::Object, name).is_none()
        && window_globals_own(m, &globals)
        && [
            "get",
            "set",
            "value",
            "writable",
            "enumerable",
            "configurable",
        ]
        .iter()
        .filter_map(|k| atom(k))
        .all(|k| op.is_none_or(|op| !crate::builtins::native_nonplain_written(m, op, k)))
}
