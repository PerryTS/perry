//! The ESM exports of a node module after `syncBuiltinESMExports()`.
//!
//! A module's ESM namespace (`import * as ns`, a named import, a re-export,
//! `import()`) and its `default` export (`module.exports`) are two objects for
//! most modules. The program writes members of the second only: the first is
//! read-only. `node:module.syncBuiltinESMExports` copies: it "updates all the
//! live bindings for builtin ES Modules to match the properties of the
//! CommonJS exports". So a read of key `k` of the namespace is what the realm
//! declares, and once that function may run, also what key `k` of the
//! `default` export reads. A module whose two objects are one needs no copy.
use super::*;

/// The realm identity of the function that copies.
pub(crate) const SYNC_BUILTIN_ESM_EXPORTS: &str = "node:module.syncBuiltinESMExports";

/// `dst` also receives what a sync copies under `key` into module namespace
/// `t`: the read of `key` on the node that holds the module's `default`
/// export from the first possible sync on.
pub(super) fn synced_read(m: &mut Model, t: Tok, ns: BuiltinNs, key: Key, dst: NodeId) {
    if m.unit_mode || matches!(key, Key::Named(a) if &*m.atoms[a as usize] == "default") {
        return;
    }
    let exports = match m.esm_synced_exports.get(&t) {
        Some(&n) => n,
        None => {
            if m.namespace_property(ns, "default").is_none() {
                return;
            }
            let n = m.node_l("synced-esm-exports");
            m.esm_synced_exports.insert(t, n);
            if m.esm_sync_runs {
                hold_default(m, t, n);
            }
            n
        }
    };
    let region = m.read_region();
    m.cons(exports, Cons::Load { key, dst, region });
}

/// `syncBuiltinESMExports` may run: a reached call of it, or unknown code
/// that holds it.
pub(crate) fn esm_sync_may_run(m: &mut Model) {
    if m.esm_sync_runs {
        return;
    }
    m.esm_sync_runs = true;
    let mut held: Vec<(Tok, NodeId)> = m.esm_synced_exports.iter().map(|(&t, &n)| (t, n)).collect();
    held.sort_unstable();
    for (t, n) in held {
        hold_default(m, t, n);
    }
}

/// `exports` holds what the `default` key of module namespace `t` reads.
fn hold_default(m: &mut Model, t: Tok, exports: NodeId) {
    let ns = m.node_l("synced-esm-namespace");
    m.add_tok(ns, t);
    let key = Key::Named(m.atom("default"));
    let region = m.thrown;
    m.cons(
        ns,
        Cons::Load {
            key,
            dst: exports,
            region,
        },
    );
}
