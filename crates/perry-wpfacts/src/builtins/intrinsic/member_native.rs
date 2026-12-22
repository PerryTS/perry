//! Member natives: the runtime function a builtin member load stands for,
//! from the realm's declaration.

use crate::builtins::*;

/// The opaque builtin function value; in explain mode, counted by the
/// arm that minted it (`perry: wpfacts explain: builtin-fn minted`).
pub(in crate::builtins) fn builtin_fn(m: &mut Model, why: &'static str) -> Tok {
    crate::family_reach::generic(m, why);
    if m.explain {
        *m.bf_mints.entry(why).or_insert(0) += 1;
    }
    anyfall("generic builtin-fn minted", &why, &"");
    m.tok(TokKind::BuiltinFn(Native::Any))
}

/// `PERRY_WPF_ANYFALL=1`: one stderr line per place a builtin member or
/// builtin function value falls back to the opaque builtin function value or
/// to `Protocol::Any` on its arguments, naming the family and member.
pub(crate) fn anyfall(why: &str, fam: &dyn std::fmt::Debug, name: &dyn std::fmt::Debug) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("PERRY_WPF_ANYFALL").is_some()) {
        eprintln!("perry: wpfacts anyfall: {why} | {fam:?} | {name:?}");
    }
}

/// Resolve the member's object reference before interning its token. The
/// receiver family locates the holder, but is never part of value identity.
/// The realm prototype a builtin object of family `fam` (`what`) reads its
/// members from (past a Buffer's own prototype, `member_native`).
pub(in crate::builtins) fn realm_holder(
    m: &Model,
    fam: Family,
    what: Option<&'static str>,
) -> Option<usize> {
    match what {
        Some("TypedArray" | "Buffer") => m.declarations.named("%TypedArray%.prototype", m),
        // Every iterator kind resolves its members as `%IteratorPrototype%`'s.
        _ if fam == Family::Iterator => m
            .declarations
            .named("%IteratorPrototype%", m)
            .or_else(|| m.declarations.named("Iterator.prototype", m)),
        Some(w) if members::bobj_family(w) == Family::Iterator => m
            .declarations
            .named("%IteratorPrototype%", m)
            .or_else(|| m.declarations.named("Iterator.prototype", m)),
        // The prototype of an object a declaration made.
        Some(w) if w.ends_with(".prototype") => m.declarations.named(w, m),
        // An ordinary object its creator gave `Object.prototype`'s chain
        // (`box_chain`: a `JSON.parse` object, 25.5.1 / 10.1.13
        // OrdinaryObjectCreate): its members are `Object.prototype`'s.
        Some(w) if members::box_chain(w) == members::BoxChain::Object => {
            m.declarations.family(Family::Object, m)
        }
        Some(w) => m.declarations.named(&format!("{w}.prototype"), m),
        None => m.declarations.family(fam, m),
    }
}

/// Whether the realm declares key `name` an accessor (`accessor` row) where
/// a builtin object of family `fam` (`what`) reads it: a load runs the
/// getter, so its value is the getter's result, never a function of the
/// chain (`Response.prototype.body`).
pub(in crate::builtins) fn realm_accessor(
    m: &Model,
    fam: Family,
    what: Option<&'static str>,
    name: &str,
) -> bool {
    realm_getter(m, fam, what, name).is_some()
}

/// The getter (its realm identity, `RegExp.prototype.flags.<get>`) of the
/// accessor `name` where a builtin object of family `fam` (`what`) reads it
/// (`realm_accessor`).
pub(in crate::builtins) fn realm_getter(
    m: &Model,
    fam: Family,
    what: Option<&'static str>,
    name: &str,
) -> Option<&'static str> {
    let own = (what == Some("Buffer"))
        .then(|| m.declarations.named("Buffer.prototype", m))
        .flatten();
    [own, realm_holder(m, fam, what)]
        .into_iter()
        .flatten()
        .find_map(|h| m.declarations.property(h, name, m))?
        .get
}

/// The declaration of the getter accessor `name` runs where a builtin
/// object of family `fam` (`what`) reads it (`realm_accessor`), when the
/// runtime declares its result (`effects::declared_at`, the getter's own
/// `.<get>` entry): a load reads that result (`effects::getter_load`).
pub(in crate::builtins) fn declared_accessor(
    m: &Model,
    fam: Family,
    what: Option<&'static str>,
    name: &str,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    let getter = realm_getter(m, fam, what, name)?;
    effects::declared_at(getter.strip_suffix(".<get>")?, "<get>")
}

/// What a load of an accessor whose getter the realm does not declare
/// (`realm_accessor`; a declared one: `effects::getter_load`) reads: the
/// host's result of the getter, unknown.
pub(in crate::builtins) fn undeclared_getter_result(m: &mut Model, dst: NodeId) {
    m.add_top(dst, |_| {
        "result of a getter the realm does not declare".into()
    });
    m.add_prim(dst, prim::ALL);
}

pub(in crate::builtins) fn member_native(
    m: &Model,
    fam: Family,
    what: Option<&'static str>,
    name: &str,
) -> Option<Native> {
    // A Buffer's own prototype first: past it the chain is a typed array's.
    if what == Some("Buffer") {
        if let Some(p) = m
            .declarations
            .named("Buffer.prototype", m)
            .and_then(|h| m.declarations.property(h, name, m))
        {
            return p.native.map(|identity| Native::Member {
                identity,
                holder: None,
            });
        }
    }
    // A typed array's chain starts at its kind's prototype
    // (`loads::view_chain`): a method only `Uint8Array.prototype` holds
    // (`toHex`, `toBase64`, `setFromHex`, `setFromBase64`; 23.3.2) is that
    // native (on another kind `undefined`: `loads::family_load`).
    if matches!(what, Some("TypedArray" | "Buffer")) {
        if let Some(identity) = m
            .declarations
            .named("Uint8Array.prototype", m)
            .and_then(|h| m.declarations.property(h, name, m))
            .and_then(|p| p.native)
        {
            return Some(Native::Member {
                identity,
                holder: None,
            });
        }
    }
    // The prototype of an object a declaration made
    // (`AbortController.prototype`): a method whose effects it declares
    // (`effects::declared_at`); any other member stays opaque.
    // A prototype every link of which the realm declares (`realm_born`:
    // `node:module.Module.prototype`, built by the runtime with exactly the
    // declared own properties): its declared method is that native, whether
    // or not its effects are declared (an undeclared native's call is the
    // unknown callee's arm, `Model::native_call`).
    // An intrinsic prototype under its exact realm name
    // (`%AsyncGeneratorPrototype%`) is such a prototype too.
    if let Some(w) = what.filter(|w| w.ends_with(".prototype") || w.starts_with('%')) {
        if effects::declared_at(w, name).is_none() && members::realm_born(w).is_none() {
            return None;
        }
        let identity = m
            .declarations
            .named(w, m)
            .and_then(|h| m.declarations.property(h, name, m))?
            .native?;
        return Some(Native::Member {
            identity,
            holder: None,
        });
    }
    let holder = realm_holder(m, fam, what)?;
    let identity = m
        .declarations
        .property(holder, name, m)
        .and_then(|p| p.native)
        .or_else(|| {
            // Past the holder, `Object.prototype`'s member, where no own
            // prototype of the family holds the key. A chain the realm
            // declares link by link (`loads::realm_chain_start`: a typed
            // array's, a Buffer's, an ArrayBuffer's, a DataView's, a
            // realm-born object's) is the realm's exactly: the key is
            // `Object.prototype`'s when that is where the chain finds it
            // (10.1.8.1: `valueOf`, `hasOwnProperty`).
            let past = match loads::realm_chain_start(what) {
                Some(p) => matches!(
                    members::realm_chain_find(p, name),
                    members::RealmFind::Own(_, at) if at.name == "Object.prototype"
                ),
                None => members::own(fam, name).is_none(),
            };
            if !past {
                return None;
            }
            let object = m.declarations.family(Family::Object, m)?;
            m.declarations.property(object, name, m)?.native
        })?;
    Some(Native::Member {
        identity,
        holder: None,
    })
}

/// Canonical coordinates are resolved with the value's shape, once.
pub(in crate::builtins) fn prototype_model(
    owner: &'static str,
    key: &'static str,
) -> Option<(Family, Option<&'static str>, &'static str)> {
    if owner == "%IteratorPrototype%" {
        return Some((Family::Iterator, None, key));
    }
    let owner = owner.strip_suffix(".prototype")?;
    let (fam, what) = match owner {
        "Object" => (Family::Object, None),
        _ => match ns_by_name(owner).and_then(loads::proto_family) {
            Some((fam, what, _)) => (fam, what),
            None => (members::bobj_family(owner), Some(owner)),
        },
    };
    Some((fam, what, key))
}

pub(crate) fn native_model(
    m: &Model,
    t: Tok,
) -> Option<(Family, Option<&'static str>, &'static str)> {
    m.native_coordinates(t)?.prototype
}

/// The three receiver-independent Object.prototype summaries already have
/// namespace tokens. Intern every path to those objects under those tokens.
pub(crate) fn canonical_native(k: TokKind, whole: bool) -> TokKind {
    if let TokKind::BuiltinFn(Native::Member { identity, .. }) = k {
        if whole {
            if let Some(ns) = ns_by_name(identity) {
                if members::ns_chain(ns) == Family::Function {
                    return TokKind::Builtin(ns);
                }
            }
        }
        if let Some(key) = identity.strip_prefix("Object.prototype.") {
            if let Some(own) = ProtoOwn::of_name(key) {
                return TokKind::Builtin(BuiltinNs::ObjectProtoOwn(own));
            }
        }
    }
    k
}
