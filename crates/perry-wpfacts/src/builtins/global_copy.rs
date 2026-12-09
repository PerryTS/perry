//! SPREAD-GLOBAL: a copy of the global object's own enumerable properties
//! (CopyDataProperties, ECMA-262 7.3.25, for a spread 13.2.5.5, a rest
//! 14.3.3.3 and `Object.assign` 20.1.2.1). The global object is an ordinary
//! object (9.3, 19) whose own keys are the realm's declared layout (the
//! `%Global%` declaration: perry-runtime global_this/populate.rs, extended
//! by a host-surface provider's globals) and what the program put on it:
//! its named globals (`global_fields`, the copy's field loop over both
//! global tokens), its stores under unknown keys (G2), its accessors. A
//! module a Worker may run also sees the members the runtime installs on
//! the Worker's global object (`%WorkerGlobal%.*`). So the copy names every
//! key it may take, and no value of it is unknown: each declared enumerable
//! member is [[Get]] as a program read of it is (`tok_load`, the arm
//! `globalThis.n` takes) and stored under its key on the target; the G2
//! stores reach the target's any-key field. A write under some key by code
//! the model does not see makes that field ⊤, now or on its replay
//! (`NativeMiss::Global`), as the any-key read of the global object does
//! (`global_shaped_read`).

use super::*;

/// May the copy from `t` name every own key of `t` (SPREAD-GLOBAL)? `t` is
/// the global object (`global_object`) of a whole-program solve whose realm
/// declares `%Global%`.
pub(crate) fn global_copy_declared(m: &Model, t: Tok) -> bool {
    !m.unit_mode && global_object(m, t) && members::realm_entry("%Global%").is_some()
}

/// The copy from the global object `s` into `d` at `site` (`any`: `d`'s
/// any-key field): each enumerable own member the realm declares is read
/// and stored under its key; the program's stores under unknown keys reach
/// `any`.
pub(crate) fn global_own_copy(m: &mut Model, s: Tok, d: Tok, any: NodeId, site: SiteId) {
    let mut names: Vec<String> = Vec::new();
    if let Some(e) = members::realm_entry("%Global%") {
        for p in e.own.iter().filter(|p| p.enumerable) {
            match (p.symbol, p.key.strip_prefix("@@")) {
                (true, Some(wk)) => names.push(format!("{WK_PREFIX}{wk}")),
                (true, None) => {}
                (false, _) => names.push(p.key.to_string()),
            }
        }
    }
    let worker = m.worker_side.iter().any(|&w| w);
    let realm = crate::native_effects::realm();
    let first = realm.partition_point(|e| e.name < WORKER_GLOBAL_PREFIX);
    let worker_names: Vec<&'static str> = match worker {
        true => realm[first..]
            .iter()
            .map_while(|e| e.name.strip_prefix(WORKER_GLOBAL_PREFIX))
            .collect(),
        false => Vec::new(),
    };
    for n in &names {
        let a = m.atom(n);
        let v = m.node_l("spread-global-own");
        tok_load(m, s, Key::Named(a), v);
        m.store_into(d, Key::Named(a), v, site);
    }
    // The runtime installs each of these as an enumerable own data
    // property (`realm_decl!` attrs 7, `set_object_field`).
    for n in worker_names {
        let a = m.atom(n);
        let v = m.node_l("spread-worker-global-own");
        worker_global_member(m, n, v);
        tok_load(m, s, Key::Named(a), v);
        m.store_into(d, Key::Named(a), v, site);
    }
    native_protocol::global_any_read_key(m, Key::any(), any);
    let star = m.atom(crate::STAR_KEY);
    if native_protocol::global_value_stored(m, s, star) {
        m.add_top(any, |_| {
            "spread of the global object written under some key by unmodeled code".into()
        });
        m.add_prim(any, prim::ALL);
    } else {
        let f = m.node_l("spread-global-unnamed");
        m.native_missing.push((s, star, NativeMiss::Global(any, f)));
    }
}

/// Both tokens that denote the global object (`global_object`): its own
/// fields may sit on either (`global_field` makes a named global's field on
/// the token its first store reached).
pub(crate) fn global_tokens(m: &mut Model) -> [Tok; 2] {
    [
        m.tok(TokKind::Builtin(BuiltinNs::GlobalThis)),
        m.tok(TokKind::Builtin(BuiltinNs::Other)),
    ]
}
