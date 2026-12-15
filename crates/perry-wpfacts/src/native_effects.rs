//! Read access to the runtime's realm table and the effect declarations it
//! carries (BFX1 S1 carrier). The table is generated once, by the build
//! script of the leaf crate perry-realm-table, from the runtime's own `#[realm(..)]` declarations: the
//! runtime's declaration is the single authority, the solver keeps no names.
//! The solver interprets them in `builtins/effects.rs` (`run_native`).
use perry_hir::realm_manifest::RealmEntry;

/// Every realm declaration, in manifest order.
pub fn realm() -> &'static [RealmEntry] {
    // R-ASYNCRES switch: PERRY_FACTS_ASYNCRES=0 drops the effects the
    // runtime declares for node:async_hooks.AsyncResource (its constructor
    // and prototype methods): `new` of it is the opaque builtin's again.
    static OFF: std::sync::OnceLock<Option<&'static [RealmEntry]>> = std::sync::OnceLock::new();
    let off = OFF.get_or_init(|| {
        std::env::var("PERRY_FACTS_ASYNCRES")
            .is_ok_and(|v| v == "0")
            .then(|| {
                let v: Vec<RealmEntry> = perry_realm_table::REALM
                    .iter()
                    .map(|e| {
                        let mut e = *e;
                        if e.name.starts_with("node:async_hooks.AsyncResource") {
                            e.effects = &[];
                        }
                        e
                    })
                    .collect();
                &*Box::leak(v.into_boxed_slice())
            })
    });
    off.unwrap_or(perry_realm_table::REALM)
}

/// Does the realm declare native callable `e` a constructor (IsConstructor,
/// ECMA-262 7.2.4)? A `kind = constructor` declaration is one. A bound native
/// (`provider = bound_method`) is one exactly when its declaration holds an
/// own `prototype` key: its birth gives it that key with [[Construct]], and a
/// native-module export the runtime's `native_nonconstructors` lists (or one
/// declared `constructable = false`) has neither (`realm_native::method`).
/// `vm.Script`, `fs.readFileSync` (node's plain functions) are constructors.
pub fn constructible(e: &RealmEntry) -> bool {
    use perry_hir::realm_manifest::RealmKind;
    match e.kind {
        RealmKind::Constructor => true,
        RealmKind::Method => own_key_order(e.facts).any(|k| k == "prototype"),
        _ => false,
    }
}

/// The declaration's `own_key_order` (its serialized facts): the string keys.
fn own_key_order(facts: &str) -> impl Iterator<Item = &str> {
    const AT: &str = "\"own_key_order\":[";
    let list = facts
        .find(AT)
        .map(|i| &facts[i + AT.len()..])
        .and_then(|rest| rest.split_once(']'))
        .map_or("", |(list, _)| list);
    list.split(',')
        .filter_map(|k| k.strip_prefix('"')?.strip_suffix('"'))
}

/// Does the realm declare, at the definition of native `name`, that its
/// algorithm never reads its `this` value (`this = ignored`)?
pub fn this_ignored(name: &str) -> bool {
    realm()
        .iter()
        .any(|e| e.name == name && e.facts.contains("\"this_ignored\":true"))
}

#[cfg(test)]
mod tests {
    use perry_hir::realm_manifest::{RealmEffect, RealmOperand, RealmSlotRoot};

    /// node: `new vm.Script(src)` and `new fs.readFileSync(p)` construct
    /// (both are plain functions with an own `prototype`); `assert.rejects`
    /// (an async function, `native_nonconstructors`) and `module.isBuiltin`
    /// (`constructable = false`) do not.
    #[test]
    fn a_bound_native_with_an_own_prototype_is_a_constructor() {
        let ctor = |n: &str| {
            super::constructible(
                super::realm()
                    .iter()
                    .find(|e| e.name == n)
                    .unwrap_or_else(|| panic!("{n} is a realm native")),
            )
        };
        assert!(ctor("node:vm.Script"));
        assert!(ctor("node:fs.readFileSync"));
        assert!(ctor("node:net.Socket"));
        assert!(!ctor("node:assert.rejects"));
        assert!(!ctor("node:module.isBuiltin"));
        assert!(!ctor("Array.prototype.filter"));
    }

    /// `static_realm_entry` and the worker-global ranges search by name.
    #[test]
    fn the_realm_is_strictly_sorted_by_name() {
        for pair in super::realm().windows(2) {
            assert!(
                pair[0].name < pair[1].name,
                "{} before {}",
                pair[0].name,
                pair[1].name
            );
        }
    }

    #[test]
    fn a_declared_native_reaches_the_solver_with_its_effects() {
        let entry = super::realm()
            .iter()
            .find(|e| e.name == "Array.prototype.filter")
            .expect("Array.prototype.filter is a realm native");
        let calls = entry
            .effects
            .iter()
            .find_map(|e| match e {
                RealmEffect::Calls {
                    callee, this, args, ..
                } => Some((callee, this, args)),
                _ => None,
            })
            .expect("filter declares the callback call");
        assert_eq!(calls.0.root, RealmSlotRoot::Arg(0));
        assert!(matches!(calls.1, RealmOperand::Slot(s) if s.root == RealmSlotRoot::Arg(1)));
        assert_eq!(calls.2.len(), 3);
        // An undeclared native carries nothing: unknown code.
        assert!(super::realm()
            .iter()
            .any(|e| e.facts.contains("\"body\"") && e.effects.is_empty()));
    }
}
