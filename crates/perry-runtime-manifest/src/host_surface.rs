//! Host-surface manifests (`host-surface-v1.json`, HOSTSURF §1): what a
//! native provider (an embedder's DOM, a native library) puts into the
//! program's realm, in the realm's own description language. One file per
//! provider. A manifest is more realm declarations from another provider,
//! loaded at compile time: its members' effects are `RealmEffect`s, run by
//! the same interpreter as the runtime's own declarations.
//!
//! Local node names are written bare in the file (`Node.prototype`); the
//! loader prefixes them with the provider (`feather-dom:Node.prototype`). A
//! reference to another provider's node carries its prefix; perry's own
//! realm is the provider `perry-realm`, and its node names are the realm
//! table's declaration names (`perry-realm:Object.prototype`,
//! `perry-realm:%Global%`). Symbol keys are spelled `@@name`.
//!
//! Every rule violation is a load error, never a fallback: a manifest that
//! does not validate describes nothing (§1.1, §1.3).
use super::{
    HostScope, PoolName, RealmCloneOf, RealmEffect, RealmOperand, RealmSlot, RealmSlotRoot,
    validate_host_effects,
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

#[path = "host_surface_legacy.rs"]
mod legacy;
pub use legacy::*;

pub const HOST_SURFACE_FORMAT: &str = "host-surface-v1";
/// The provider name of perry's own realm in a host-surface manifest.
pub const REALM_PROVIDER: &str = "perry-realm";
/// The realm's global object, the one realm object a provider may extend.
pub const REALM_GLOBAL: &str = "%Global%";

/// One provider's manifest (§1.1).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostSurface {
    pub format: String,
    /// The namespace of every node name the manifest declares.
    pub provider: String,
    /// The provider's source revision: recorded, not interpreted.
    pub build: String,
    /// The perry targets whose link includes this provider.
    pub targets: Vec<String>,
    /// The other providers' objects this manifest adds keys to: the only
    /// way to do so.
    #[serde(default)]
    pub extends: Vec<HostExtends>,
    pub binding: HostBinding,
    /// The realm's global object continues on this provider's global
    /// interface (`Window`).
    #[serde(default)]
    pub realm: Option<HostRealm>,
    #[serde(default)]
    pub pools: Vec<HostPool>,
    /// Tag -> interface relations of `fresh_by_tag` results and births
    /// (§1.4.4), by name.
    #[serde(default, deserialize_with = "unique_map")]
    pub tag_relations: BTreeMap<String, HostTagRelation>,
    pub objects: Vec<HostObject>,
    /// Own keys the provider puts on the realm's global object.
    #[serde(default)]
    pub globals: Vec<HostMember>,
    #[serde(default)]
    pub births: Vec<HostBirth>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostExtends {
    pub provider: String,
    /// Node names of that provider, as it writes them (`%Global%`).
    pub objects: Vec<String>,
    /// Own keys of the extended objects whose base entry this provider's
    /// own declaration takes the place of, for its target (feather's
    /// window installers define `setTimeout`, `console`, ... before the
    /// program's first instruction). Each must be an own key of the base
    /// object and declared by this provider; any other collision stays an
    /// error.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replaces: Vec<String>,
}

/// How a member is called directly (§1.5).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostBinding {
    pub abi: HostAbi,
    pub kind: HostBindingKind,
    /// `function-endpoint`: the endpoint every operation is dispatched by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    /// `function-endpoint`: the exported shim perry calls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shim: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum HostAbi {
    PerryBindingCallV1,
    PerryExternC,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum HostBindingKind {
    /// Each member's entry is `{"operation": "kX"}`.
    FunctionEndpoint,
    /// Each member's entry is `{"symbol": "name"}`.
    Symbol,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostRealm {
    /// The interface of the global object (`Window`).
    pub global: String,
    pub complete: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostPool {
    pub name: String,
}

/// The interface of an element by its tag (Blink's `html_tag_names`):
/// `map` for the tags it lists, `default` for any other.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostTagRelation {
    #[serde(deserialize_with = "unique_map")]
    pub map: BTreeMap<String, String>,
    pub default: String,
}

/// Instances the provider makes without a program call (§1.4.3).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostBirth {
    /// `Element+`: an instance of one of `interfaces`, or of any interface
    /// of tag relation `relation` (exactly one of the two).
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interfaces: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relation: Option<String>,
    /// The pools these instances are in.
    #[serde(default)]
    pub pools: Vec<String>,
}

/// A JSON object whose keys are unique: a repeated key is a load error,
/// where a plain map would keep the last value.
fn unique_map<'de, D, V>(d: D) -> Result<BTreeMap<String, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    V: Deserialize<'de>,
{
    struct Unique<V>(std::marker::PhantomData<V>);
    impl<'de, V: Deserialize<'de>> serde::de::Visitor<'de> for Unique<V> {
        type Value = BTreeMap<String, V>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object with unique keys")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut a: A,
        ) -> Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            while let Some((k, v)) = a.next_entry::<String, V>()? {
                if out.contains_key(&k) {
                    return Err(serde::de::Error::custom(format!(
                        "key {k:?} is listed twice"
                    )));
                }
                out.insert(k, v);
            }
            Ok(out)
        }
    }
    d.deserialize_map(Unique(std::marker::PhantomData))
}

/// An interface object (`Node`), an interface prototype
/// (`Node.prototype`), or the own keys of every instance (`Node.instance`).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostObject {
    pub name: String,
    pub interface: String,
    /// Its [[Prototype]], `null` for none. Required.
    #[serde(deserialize_with = "nullable")]
    pub parent: Option<String>,
    /// It has no own key the manifest does not list (§1.3).
    pub complete: bool,
    #[serde(default)]
    pub members: Vec<HostMember>,
    /// The interface object's [[Construct]] (WebIDL §3.7.1, from the IDL
    /// constructor operations); interface objects only. Absent: the
    /// manifest says nothing about `new I(..)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub construct: Option<HostConstruct>,
    /// The indexed properties of every instance (WebIDL §3.9: the
    /// interface declares an indexed property getter); `I.instance` only
    /// (`legacy`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indexed: Option<HostIndexed>,
    /// The named properties of every instance (WebIDL §3.9: the interface
    /// declares a named property getter); `I.instance` only (`legacy`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub named: Option<HostNamed>,
}

/// What `new I(..)` and `super(..)` into interface object `I` do.
///
/// With an `entry` (a constructor operation): the effects on the arguments
/// run, with the same vocabulary as a method's, and the result is implicit:
/// a platform object of `I` whose [[Prototype]] is `new.target.prototype`
/// (`I.prototype` for `new I()`; for `super()` in `class X extends I`, the
/// prototype of the class `new` named, X.prototype or a subclass's). It
/// passes `is(_, I)` and the brand check of every interface `I` inherits
/// from. `this` names that object, and it is the call's result, so a
/// `stores(.. -> result)` writes into it too (`result` is a store target
/// only, as in every declaration); `returns` is refused (the result is the
/// object). Empty effects: the birth is the only effect.
///
/// Without an `entry`: the illegal constructor (an interface without a
/// constructor operation): exactly `throws: ["perry-realm:TypeError"]`, no
/// args, no effects; `new I()` and `super()` throw and make nothing.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostConstruct {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<HostEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<HostArg>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<RealmEffect>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub throws: Vec<String>,
}

/// The one error the illegal constructor throws.
pub const ILLEGAL_CONSTRUCT_THROWS: &str = "perry-realm:TypeError";

fn nullable<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(d)
}

/// One own property (§1.2).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostMember {
    /// Ordinary spelling, or `@@iterator` for a symbol key.
    pub key: String,
    pub kind: HostMemberKind,
    /// writable | enumerable << 1 | configurable << 2.
    pub attributes: u8,
    /// A method's `length`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<u32>,
    /// A method's entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<HostEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<HostArg>,
    /// What a method does to its inputs; `["open"]` is unknown code.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<RealmEffect>,
    /// The errors it may throw, as nodes (`perry-realm:TypeError`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub throws: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub get: Option<HostFunction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<HostFunction>,
    /// A data member holding a node (`perry-realm:Array.prototype.values`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// A data member holding a primitive of this type.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub value_type: Option<HostPrim>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum HostMemberKind {
    Method,
    Accessor,
    Data,
    NamedGetterMethod,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum HostPrim {
    Undefined,
    Null,
    Boolean,
    Number,
    String,
}

/// An accessor's getter or setter.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostFunction {
    pub entry: HostEntry,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<HostArg>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<RealmEffect>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub throws: Vec<String>,
}

/// The provider's own name of the code a call runs: an opaque operation
/// (`kOp_appendChild`) or a linked symbol.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum HostEntry {
    Operation(String),
    Symbol(String),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HostArg {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub idl: String,
}

/// Perry's own realm, as a manifest sees it: the realm table's
/// declarations by name and their own keys.
pub trait StaticRealm {
    fn has(&self, name: &str) -> bool;
    /// `key` (`@@name` for a symbol) is an own key of declaration `name`.
    fn own_key(&self, name: &str, key: &str) -> bool;
}

/// Parses and validates the manifests one link includes for compile
/// target `target`, each given with where it came from. A provider ships
/// one manifest per target (mac and iOS surfaces differ); one that does not
/// list `target` belongs to another link. The result has
/// provider-qualified names throughout. Every violation is reported; any
/// one fails the load.
pub fn load(
    manifests: &[(&str, &str)],
    target: &str,
    realm: &dyn StaticRealm,
) -> Result<Vec<HostSurface>, Vec<String>> {
    let mut errors = Vec::new();
    let mut surfaces = Vec::new();
    for (origin, text) in manifests {
        match parse(text) {
            Ok(s) if !s.targets.iter().any(|t| t == target) => errors.push(format!(
                "{origin}: the manifest is for targets {:?}, not for target {target}",
                s.targets
            )),
            Ok(s) => surfaces.push(s),
            Err(es) => errors.extend(es.into_iter().map(|e| format!("{origin}: {e}"))),
        }
    }
    if errors.is_empty() {
        validate(&surfaces, realm)?;
        return Ok(surfaces);
    }
    Err(errors)
}

/// Reads one manifest and prefixes its local names with its provider.
pub fn parse(text: &str) -> Result<HostSurface, Vec<String>> {
    let mut s: HostSurface = serde_json::from_str(text).map_err(|e| vec![e.to_string()])?;
    let mut errors = Vec::new();
    if s.format != HOST_SURFACE_FORMAT {
        errors.push(format!(
            "format is {:?}, expected {HOST_SURFACE_FORMAT:?}",
            s.format
        ));
    }
    if s.provider.is_empty() || s.provider.contains(':') || s.provider == REALM_PROVIDER {
        errors.push(format!(
            "provider {:?} is not a provider name (non-empty, no `:`, not {REALM_PROVIDER})",
            s.provider
        ));
    }
    let declared = s
        .objects
        .iter()
        .map(|o| ("object", &o.name))
        .chain(s.pools.iter().map(|p| ("pool", &p.name)))
        .chain(s.tag_relations.keys().map(|r| ("tag relation", r)))
        .chain(s.births.iter().map(|b| ("birth", &b.name)));
    for (what, name) in declared {
        if name.is_empty() || name.contains(':') {
            errors.push(format!(
                "{what} {name:?}: a declared name is local: non-empty and unprefixed"
            ));
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    s.qualify();
    Ok(s)
}

impl HostSurface {
    /// Prefixes every bare node, interface, pool and relation name with the
    /// provider.
    fn qualify(&mut self) {
        let p = self.provider.clone();
        let q = |n: &str| -> String {
            if n.contains(':') {
                n.to_string()
            } else {
                format!("{p}:{n}")
            }
        };
        let names = |ns: &mut Vec<String>| ns.iter_mut().for_each(|n| *n = q(n.as_str()));
        for o in &mut self.objects {
            o.name = q(&o.name);
            o.interface = q(&o.interface);
            if let Some(parent) = &mut o.parent {
                *parent = q(parent.as_str());
            }
            o.members.iter_mut().for_each(|m| m.qualify(&q));
            if let Some(c) = &mut o.construct {
                qualify_effects(&mut c.effects, &q);
                c.throws.iter_mut().for_each(|t| *t = q(t.as_str()));
            }
            legacy::qualify(o, &q);
        }
        self.globals.iter_mut().for_each(|m| m.qualify(&q));
        if let Some(realm) = &mut self.realm {
            realm.global = q(&realm.global);
        }
        for pool in &mut self.pools {
            pool.name = q(&pool.name);
        }
        self.tag_relations = std::mem::take(&mut self.tag_relations)
            .into_iter()
            .map(|(name, mut r)| {
                r.map.values_mut().for_each(|i| *i = q(i.as_str()));
                r.default = q(&r.default);
                (q(&name), r)
            })
            .collect();
        for b in &mut self.births {
            b.name = q(&b.name);
            names(&mut b.interfaces);
            if let Some(r) = &mut b.relation {
                *r = q(r.as_str());
            }
            names(&mut b.pools);
        }
    }
}

impl HostMember {
    fn qualify(&mut self, q: &dyn Fn(&str) -> String) {
        qualify_effects(&mut self.effects, q);
        self.throws.iter_mut().for_each(|t| *t = q(t.as_str()));
        for f in self.get.iter_mut().chain(self.set.iter_mut()) {
            qualify_effects(&mut f.effects, q);
            f.throws.iter_mut().for_each(|t| *t = q(t.as_str()));
        }
        if let Some(v) = &mut self.value {
            *v = q(v.as_str());
        }
    }
}

/// Every realm name an operand of `effects` spells (a prototype, a native
/// function value, a namespace, an accessor), nested blocks included.
pub fn operand_names(effects: &[RealmEffect], out: &mut dyn FnMut(&str)) {
    let out = std::cell::RefCell::new(out);
    qualify_effects(&mut effects.to_vec(), &|n| {
        (out.borrow_mut())(n);
        n.to_string()
    });
}

fn qualify_effects(effects: &mut [RealmEffect], q: &dyn Fn(&str) -> String) {
    fn slot(s: &mut RealmSlot, q: &dyn Fn(&str) -> String) {
        match &mut s.root {
            RealmSlotRoot::Native(n) | RealmSlotRoot::Pool(n) if !n.0.contains(':') => {
                *n = PoolName(Box::leak(q(n.0).into_boxed_str()));
            }
            _ => {}
        }
    }
    fn name(n: &mut Cow<'static, str>, q: &dyn Fn(&str) -> String) {
        *n = Cow::Owned(q(n));
    }
    fn operand(o: &mut RealmOperand, q: &dyn Fn(&str) -> String) {
        match o {
            RealmOperand::Integer(_)
            | RealmOperand::Prim(_)
            | RealmOperand::Str(_)
            | RealmOperand::Bound
            | RealmOperand::Json
            | RealmOperand::RuntimeError
            | RealmOperand::Unknown
            | RealmOperand::Never => {}
            RealmOperand::Slot(s) | RealmOperand::Clone(RealmCloneOf::Slot(s)) => slot(s, q),
            RealmOperand::Clone(RealmCloneOf::Any(protos)) => {
                protos.to_mut().iter_mut().for_each(|p| name(p, q))
            }
            RealmOperand::Fresh {
                proto,
                elems,
                fields,
                slots,
                ..
            } => {
                if *proto != "null" {
                    name(proto, q);
                }
                elems.to_mut().iter_mut().for_each(|e| operand(e, q));
                for f in fields.to_mut() {
                    match f {
                        super::RealmFreshField::Data(f) => operand(&mut f.value, q),
                        super::RealmFreshField::Accessor { accessor, .. } => {
                            for path in accessor.get.iter_mut().chain(&mut accessor.set) {
                                name(path, q);
                            }
                        }
                    }
                }
                slots
                    .to_mut()
                    .iter_mut()
                    .for_each(|f| operand(&mut f.value, q));
            }
            RealmOperand::Promise { value, reject } => value
                .to_mut()
                .iter_mut()
                .chain(reject.to_mut().iter_mut())
                .for_each(|v| operand(v, q)),
            RealmOperand::Native(path) | RealmOperand::Namespace(path) => name(path, q),
            RealmOperand::Species {
                of, args, elems, ..
            } => {
                slot(of, q);
                args.to_mut().iter_mut().for_each(|a| operand(a, q));
                elems.to_mut().iter_mut().for_each(|s| slot(s, q));
            }
            RealmOperand::Array { items: members, .. }
            | RealmOperand::Union(members)
            | RealmOperand::Or(members) => members.to_mut().iter_mut().for_each(|m| operand(m, q)),
            RealmOperand::Is { slot: s, interface } => {
                slot(s, q);
                name(interface, q);
            }
            RealmOperand::FreshByTag { relation, .. } => name(relation, q),
            RealmOperand::Interned { fields, .. } => fields
                .to_mut()
                .iter_mut()
                .for_each(|f| operand(&mut f.value, q)),
            RealmOperand::Global => {}
            RealmOperand::Spread(s) => slot(s, q),
        }
    }
    for e in effects {
        match e {
            RealmEffect::Choose(block) => qualify_effects(block.to_mut(), q),
            RealmEffect::Bind(o) | RealmEffect::Yield(o) => operand(o, q),
            RealmEffect::SameObject { left, right }
            | RealmEffect::StrictEqual { left, right }
            | RealmEffect::GreaterThan { left, right } => {
                slot(left, q);
                slot(right, q);
            }
            RealmEffect::IsInteger { slot: s, .. } | RealmEffect::NumericStep { slot: s, .. } => {
                slot(s, q)
            }
            RealmEffect::When { effects, .. } => qualify_effects(effects.to_mut(), q),
            RealmEffect::Reads(slots) => slots.to_mut().iter_mut().for_each(|s| slot(s, q)),
            RealmEffect::GetOnce(s)
            | RealmEffect::Coerce { slot: s, .. }
            | RealmEffect::Escapes(s)
            | RealmEffect::AsyncResource(s)
            | RealmEffect::StoresBytes(s)
            | RealmEffect::Detaches(s)
            | RealmEffect::TransferList(s)
            | RealmEffect::Identity(s) => slot(s, q),
            RealmEffect::Calls {
                callee, this, args, ..
            } => {
                slot(callee, q);
                operand(this, q);
                args.to_mut().iter_mut().for_each(|a| operand(a, q));
            }
            RealmEffect::Stores {
                src,
                dst,
                interface,
            } => {
                operand(src, q);
                slot(dst, q);
                if let Some(i) = interface {
                    name(i, q);
                }
            }
            RealmEffect::SetsProto { obj, proto } => {
                slot(obj, q);
                slot(proto, q);
            }
            RealmEffect::Returns(o) | RealmEffect::Throws(o) => operand(o, q),
            RealmEffect::UtilFormat(_) | RealmEffect::StoresFresh | RealmEffect::Open => {}
        }
    }
}

/// What every manifest of the link declares: the node names (objects and
/// births) and interfaces of all providers.
struct Index<'a> {
    realm: &'a dyn StaticRealm,
    nodes: BTreeSet<&'a str>,
    interfaces: BTreeSet<&'a str>,
    providers: BTreeMap<&'a str, &'a HostSurface>,
}

impl Index<'_> {
    /// A node a reference may name: perry's realm table or a provider's.
    fn resolves(&self, name: &str) -> bool {
        match name.split_once(':') {
            Some((REALM_PROVIDER, rest)) => self.realm.has(rest),
            Some(_) => self.nodes.contains(name),
            None => false,
        }
    }
}

/// The effects scope of one manifest: its own pools and tag relations,
/// every provider's interfaces.
struct Scope<'a> {
    index: &'a Index<'a>,
    pools: BTreeSet<&'a str>,
    relations: BTreeSet<&'a str>,
}

impl HostScope for Scope<'_> {
    fn pool(&self, name: &str) -> bool {
        self.pools.contains(name)
    }
    fn interface(&self, name: &str) -> bool {
        self.index.interfaces.contains(name)
    }
    fn relation(&self, name: &str) -> bool {
        self.relations.contains(name)
    }
}

/// Checks parsed (qualified) manifests against each other and against
/// perry's realm (§1.1, §1.3, §1.4).
pub fn validate(surfaces: &[HostSurface], realm: &dyn StaticRealm) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    let mut index = Index {
        realm,
        nodes: BTreeSet::new(),
        interfaces: BTreeSet::new(),
        providers: BTreeMap::new(),
    };
    for s in surfaces {
        if index.providers.insert(&s.provider, s).is_some() {
            errors.push(format!("provider {} is declared twice", s.provider));
        }
        for o in &s.objects {
            if !index.nodes.insert(&o.name) {
                errors.push(format!(
                    "{}: object {} is declared twice",
                    s.provider, o.name
                ));
            }
            index.interfaces.insert(&o.interface);
        }
        for b in &s.births {
            if !index.nodes.insert(&b.name) {
                errors.push(format!(
                    "{}: birth {} is declared twice or is also an object",
                    s.provider, b.name
                ));
            }
        }
    }
    let mut global_keys: BTreeMap<&str, &str> = BTreeMap::new();
    let mut global_realm: Option<&str> = None;
    for s in surfaces {
        let mut at = |e: String| errors.push(format!("{}: {e}", s.provider));
        surface(s, &index, &mut at);
        for g in &s.globals {
            if let Some(other) = global_keys.insert(&g.key, &s.provider) {
                at(format!(
                    "global {} is also declared by provider {other}",
                    g.key
                ));
            }
        }
        if s.realm.is_some()
            && let Some(other) = global_realm.replace(&s.provider)
        {
            at(format!("realm.global is also set by provider {other}"));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// The checks of one manifest.
fn surface(s: &HostSurface, index: &Index<'_>, err: &mut dyn FnMut(String)) {
    if s.build.is_empty() {
        err("build is empty".into());
    }
    let mut targets = BTreeSet::new();
    if s.targets.is_empty() {
        err("targets names no target".into());
    }
    for t in &s.targets {
        if t.is_empty() || !targets.insert(t) {
            err(format!("target {t:?} is empty or listed twice"));
        }
    }
    binding(&s.binding, err);

    let own = |n: &str| {
        n.strip_prefix(&s.provider)
            .is_some_and(|r| r.starts_with(':'))
    };
    let objects: BTreeMap<&str, &HostObject> =
        s.objects.iter().map(|o| (o.name.as_str(), o)).collect();
    let mut pools = BTreeSet::new();
    for p in &s.pools {
        if !pools.insert(p.name.as_str()) {
            err(format!("pool {} is declared twice", p.name));
        }
    }
    let relations: BTreeSet<&str> = s.tag_relations.keys().map(String::as_str).collect();
    let scope = Scope {
        index,
        pools,
        relations,
    };

    // The realm's global object: extended by `globals` and `realm`, and by
    // nothing else (§1.1).
    let realm_global = format!("{REALM_PROVIDER}:{REALM_GLOBAL}");
    let mut extended = BTreeSet::new();
    let mut replaced: BTreeSet<&str> = BTreeSet::new();
    for x in &s.extends {
        for k in &x.replaces {
            let base =
                x.provider == REALM_PROVIDER && x.objects.iter().any(|o| index.realm.own_key(o, k));
            if !base {
                err(format!(
                    "extends {}: replaces {k}, which is no own key of {:?}",
                    x.provider, x.objects
                ));
            }
            if !s.globals.iter().any(|g| g.key == *k) {
                err(format!(
                    "extends {}: replaces {k}, which this manifest does not declare",
                    x.provider
                ));
            }
            if !replaced.insert(k.as_str()) {
                err(format!("extends {}: replaces {k} twice", x.provider));
            }
        }
        for o in &x.objects {
            let node = format!("{}:{o}", x.provider);
            let exists = if x.provider == REALM_PROVIDER {
                index.realm.has(o)
            } else {
                x.provider != s.provider
                    && index
                        .providers
                        .get(x.provider.as_str())
                        .is_some_and(|p| p.objects.iter().any(|po| po.name == node))
            };
            if !exists {
                err(format!(
                    "extends {node}, which is no object of another provider"
                ));
            }
            extended.insert(node);
        }
    }
    let extends_global = !s.globals.is_empty() || s.realm.is_some();
    if extends_global && !extended.contains(&realm_global) {
        err(format!(
            "globals/realm add to {realm_global}, which `extends` does not name"
        ));
    }
    for node in &extended {
        if !(extends_global && *node == realm_global) {
            err(format!(
                "extends {node}, but the manifest adds no key to it"
            ));
        }
    }

    if let Some(realm) = &s.realm {
        if !realm.complete {
            err("realm.complete is false: an incomplete global is not describable".into());
        }
        let proto = format!("{}.prototype", realm.global);
        if !own(&realm.global) || !objects.contains_key(proto.as_str()) {
            err(format!("realm.global {}: no object {proto}", realm.global));
        }
    }

    for o in &s.objects {
        object(s, o, index, &scope, &objects, err);
    }

    let mut globals = BTreeSet::new();
    for g in &s.globals {
        let at = format!("{realm_global}.{}", g.key);
        if !globals.insert(g.key.as_str()) {
            err(format!("{at}: key is declared twice"));
        }
        if index.realm.own_key(REALM_GLOBAL, &g.key) && !replaced.contains(g.key.as_str()) {
            err(format!("{at}: already an own key of {realm_global}"));
        }
        member(s, &at, g, index, &scope, err);
    }

    // An interface a birth or a tag relation names has its prototype
    // object in this manifest.
    let interface = |at: &str, i: &str, err: &mut dyn FnMut(String)| {
        let proto = format!("{i}.prototype");
        if !own(i) || !objects.contains_key(proto.as_str()) {
            err(format!("{at}: interface {i} has no object {proto}"));
        }
    };
    for b in &s.births {
        let at = format!("birth {}", b.name);
        match (&b.relation, b.interfaces.is_empty()) {
            (None, false) => {}
            (Some(r), true) if scope.relations.contains(r.as_str()) => {}
            (Some(r), true) => err(format!("{at}: tag relation {r} is not declared")),
            _ => err(format!(
                "{at}: names exactly one of interfaces and relation"
            )),
        }
        for i in &b.interfaces {
            interface(&at, i, &mut *err);
        }
        for p in &b.pools {
            if !scope.pools.contains(p.as_str()) {
                err(format!("birth {}: pool {p} is not declared", b.name));
            }
        }
    }

    for (name, r) in &s.tag_relations {
        let at = format!("tag relation {name}");
        for i in r.map.values().chain(std::iter::once(&r.default)) {
            interface(&at, i, &mut *err);
        }
    }
}

fn binding(b: &HostBinding, err: &mut dyn FnMut(String)) {
    let endpoint = b.endpoint.as_deref().is_some_and(|e| !e.is_empty());
    let shim = b.shim.as_deref().is_some_and(|e| !e.is_empty());
    match (b.kind, b.abi) {
        (HostBindingKind::FunctionEndpoint, HostAbi::PerryBindingCallV1) if endpoint && shim => {}
        (HostBindingKind::FunctionEndpoint, HostAbi::PerryBindingCallV1) => {
            err("binding function-endpoint needs an endpoint and a shim".into())
        }
        (HostBindingKind::Symbol, HostAbi::PerryExternC)
            if b.endpoint.is_none() && b.shim.is_none() => {}
        (HostBindingKind::Symbol, HostAbi::PerryExternC) => {
            err("binding symbol takes no endpoint or shim".into())
        }
        (kind, abi) => err(format!(
            "binding kind {kind:?} does not go with abi {abi:?}"
        )),
    }
}

fn object(
    s: &HostSurface,
    o: &HostObject,
    index: &Index<'_>,
    scope: &Scope<'_>,
    objects: &BTreeMap<&str, &HostObject>,
    err: &mut dyn FnMut(String),
) {
    // `I`, `I.prototype` or `I.instance` of its own interface `I`.
    let local = o.name.split_once(':').map_or("", |(_, l)| l);
    let base = local
        .strip_suffix(".prototype")
        .or_else(|| local.strip_suffix(".instance"))
        .unwrap_or(local);
    let interface = o.interface.split_once(':');
    if base.is_empty() || base.contains('.') || interface != Some((s.provider.as_str(), base)) {
        err(format!(
            "object {}: the name is not `I`, `I.prototype` or `I.instance` of its interface {}",
            o.name, o.interface
        ));
    }
    if !o.complete {
        err(format!(
            "object {}: complete is false; every object of a manifest lists all its own keys",
            o.name
        ));
    }
    if let Some(p) = o.parent.as_deref().filter(|p| !index.resolves(p)) {
        err(format!("object {}: parent {p} does not resolve", o.name));
    }
    // The chain of local parents ends (the realm's and other providers'
    // chains are theirs).
    let mut seen = BTreeSet::from([o.name.as_str()]);
    let mut link = o;
    while let Some(next) = link.parent.as_deref().and_then(|p| objects.get(p).copied()) {
        if !seen.insert(next.name.as_str()) {
            err(format!("object {}: its parent chain is a cycle", o.name));
            break;
        }
        link = next;
    }
    let mut keys = BTreeSet::new();
    for m in &o.members {
        let at = format!("{}.{}", o.name, m.key);
        if !keys.insert(m.key.as_str()) {
            err(format!("{at}: key is declared twice"));
        }
        member(s, &at, m, index, scope, err);
    }
    if let Some(c) = &o.construct {
        let proto = format!("{}.prototype", o.name);
        let holder = InterfaceHolder {
            is_interface: local == base,
            has_prototype: objects.contains_key(proto.as_str()),
            proto,
        };
        construct(s, o, c, &holder, scope, err);
    }
    legacy::validate(o, local, index, scope, err);
}

/// What `construct` needs to know of the object that has one.
struct InterfaceHolder {
    /// It is `I`, neither `I.prototype` nor `I.instance`.
    is_interface: bool,
    /// The manifest declares the object `proto`.
    has_prototype: bool,
    proto: String,
}

/// `construct` of object `o` (`HostConstruct`): on an interface object
/// whose own `prototype` is its interface's prototype object; a
/// constructor operation, or exactly the illegal constructor.
fn construct(
    s: &HostSurface,
    o: &HostObject,
    c: &HostConstruct,
    holder: &InterfaceHolder,
    scope: &Scope<'_>,
    err: &mut dyn FnMut(String),
) {
    let at = format!("{}.<construct>", o.name);
    if !holder.is_interface {
        err(format!(
            "{at}: only an interface object `I` has a construct"
        ));
    }
    let proto = &holder.proto;
    let holds = o.members.iter().any(|m| {
        m.key == "prototype"
            && m.kind == HostMemberKind::Data
            && m.value.as_deref() == Some(proto.as_str())
    });
    if !holds || !holder.has_prototype {
        err(format!(
            "{at}: the interface object has no own data member prototype holding object {proto}"
        ));
    }
    match &c.entry {
        Some(entry) => {
            let body = HostCall {
                entry,
                args: &c.args,
                effects: &c.effects,
                throws: &c.throws,
                construct: true,
            };
            call(s, &at, body, scope, err)
        }
        None => {
            if !c.args.is_empty() || !c.effects.is_empty() || c.throws != [ILLEGAL_CONSTRUCT_THROWS]
            {
                err(format!(
                    "{at}: a construct without an entry is the illegal constructor: exactly throws [{ILLEGAL_CONSTRUCT_THROWS}], no args, no effects"
                ));
            }
        }
    }
}

fn member(
    s: &HostSurface,
    at: &str,
    m: &HostMember,
    index: &Index<'_>,
    scope: &Scope<'_>,
    err: &mut dyn FnMut(String),
) {
    if m.key.is_empty() || m.key == "@@" {
        err(format!("{at}: the key is empty"));
    }
    if m.attributes & !7 != 0 {
        err(format!(
            "{at}: attributes {} has bits beyond 7",
            m.attributes
        ));
    }
    let function = !m.args.is_empty() || !m.effects.is_empty() || !m.throws.is_empty();
    let data = m.value.is_some() || m.value_type.is_some();
    let accessor = m.get.is_some() || m.set.is_some();
    match m.kind {
        HostMemberKind::Method | HostMemberKind::NamedGetterMethod => {
            if data || accessor {
                err(format!("{at}: a method has no value, type, get or set"));
            }
            if m.length.is_none() {
                err(format!("{at}: a method needs its length"));
            }
            match &m.entry {
                Some(entry) => {
                    let body = HostCall {
                        entry,
                        args: &m.args,
                        effects: &m.effects,
                        throws: &m.throws,
                        construct: false,
                    };
                    call(s, at, body, scope, err)
                }
                None => err(format!("{at}: a method needs an entry")),
            }
        }
        HostMemberKind::Accessor => {
            if data || function || m.entry.is_some() || m.length.is_some() {
                err(format!(
                    "{at}: an accessor has only get and set (no entry, length, args, effects, throws, value or type)"
                ));
            }
            if m.attributes & 1 != 0 {
                err(format!(
                    "{at}: an accessor has no [[Writable]] (attributes bit 0)"
                ));
            }
            if !accessor {
                err(format!("{at}: an accessor needs a get or a set"));
            }
            for (which, f) in [("get", &m.get), ("set", &m.set)] {
                if let Some(f) = f {
                    let at = format!("{at}.<{which}>");
                    let body = HostCall {
                        entry: &f.entry,
                        args: &f.args,
                        effects: &f.effects,
                        throws: &f.throws,
                        construct: false,
                    };
                    call(s, &at, body, scope, err);
                }
            }
        }
        HostMemberKind::Data => {
            if function || accessor || m.entry.is_some() || m.length.is_some() {
                err(format!(
                    "{at}: a data member has only a value or a type (no entry, length, args, effects, throws, get or set)"
                ));
            }
            match (&m.value, &m.value_type) {
                (Some(v), None) if !index.resolves(v) => {
                    err(format!("{at}: value {v} does not resolve"))
                }
                (Some(_), None) | (None, Some(_)) => {}
                _ => err(format!(
                    "{at}: a data member needs exactly one of value (a node) and type (a primitive)"
                )),
            }
        }
    }
}

/// A body the realm calls: a method, a getter or setter, or a constructor.
struct HostCall<'a> {
    entry: &'a HostEntry,
    args: &'a [HostArg],
    effects: &'a [RealmEffect],
    throws: &'a [String],
    construct: bool,
}

fn call(
    s: &HostSurface,
    at: &str,
    body: HostCall<'_>,
    scope: &Scope<'_>,
    err: &mut dyn FnMut(String),
) {
    let HostCall {
        entry,
        args,
        effects,
        throws,
        construct,
    } = body;
    let index = scope.index;
    match (s.binding.kind, entry) {
        (HostBindingKind::FunctionEndpoint, HostEntry::Operation(op))
        | (HostBindingKind::Symbol, HostEntry::Symbol(op)) => {
            if op.is_empty() {
                err(format!("{at}: the entry is empty"));
            }
        }
        _ => err(format!(
            "{at}: entry {entry:?} does not go with binding kind {:?}",
            s.binding.kind
        )),
    }
    if args.iter().any(|a| a.idl.is_empty()) {
        err(format!("{at}: an argument has no idl type"));
    }
    // A constructor's result is implicit (`HostConstruct`): it may have no
    // other effect, and it returns nothing else.
    if effects.is_empty() && !construct {
        err(format!(
            "{at}: effects is empty; a member states its effects, [\"open\"] for unknown code"
        ));
    }
    if construct && effects.iter().any(|e| matches!(e, RealmEffect::Returns(_))) {
        err(format!(
            "{at}: a construct returns nothing; its result is the object it makes"
        ));
    }
    if let Err(e) = validate_host_effects(at, effects, &|n: &str| index.resolves(n), scope) {
        err(e);
    }
    for t in throws {
        if !index.resolves(t) {
            err(format!("{at}: throws {t}, which does not resolve"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The part of perry's realm table the fixtures name.
    struct Realm;
    impl StaticRealm for Realm {
        fn has(&self, name: &str) -> bool {
            [
                "Object.prototype",
                "Function.prototype",
                "Error.prototype",
                "TypeError",
                "%Global%",
                "Array.prototype.entries",
                "Array.prototype.keys",
                "Array.prototype.values",
                "Array.prototype.forEach",
            ]
            .contains(&name)
        }
        fn own_key(&self, name: &str, key: &str) -> bool {
            name == REALM_GLOBAL
                && ["Object", "Array", "globalThis", "console", "setTimeout"].contains(&key)
        }
    }

    macro_rules! fixture {
        ($file:literal) => {
            (
                $file,
                include_str!(concat!("../tests/host_surface/", $file)),
            )
        };
    }

    pub(super) fn load_one(f: (&str, &str)) -> Result<Vec<HostSurface>, Vec<String>> {
        load(&[f], "native-browser", &Realm)
    }

    #[test]
    fn the_native_click_toy_loads_with_qualified_names() {
        let s = load_one(fixture!("valid-native-click.json")).unwrap();
        let s = &s[0];
        let node = s
            .objects
            .iter()
            .find(|o| o.name == "test-dom:Node.prototype")
            .unwrap();
        assert_eq!(node.interface, "test-dom:Node");
        assert_eq!(
            node.parent.as_deref(),
            Some("test-dom:EventTarget.prototype")
        );
        let append = node
            .members
            .iter()
            .find(|m| m.key == "appendChild")
            .unwrap();
        assert!(matches!(
            append.effects[0],
            RealmEffect::Stores { ref dst, .. }
                if dst.root == RealmSlotRoot::Pool(PoolName("test-dom:nodes"))
        ));
        assert_eq!(
            append.throws,
            ["perry-realm:TypeError", "test-dom:DOMException"]
        );
        assert_eq!(s.realm.as_ref().unwrap().global, "test-dom:Window");
        assert_eq!(s.births[1].relation.as_deref(), Some("test-dom:html-tags"));
        let tags = &s.tag_relations["test-dom:html-tags"];
        assert_eq!(tags.map["p"], "test-dom:HTMLParagraphElement");
        assert_eq!(tags.default, "test-dom:HTMLUnknownElement");
    }

    /// HOSTSURF decisions (a)-(c): a global that `replaces` a key of perry's
    /// `%Global%` takes its place; `global` and a last-argument `spread`
    /// are legal in a manifest's effects.
    #[test]
    fn a_replacing_global_and_the_timer_forms_load() {
        let s = load_one(fixture!("valid-replaces.json")).unwrap();
        assert_eq!(s[0].extends[0].replaces, ["setTimeout", "console"]);
        let set_timeout = s[0].globals.iter().find(|g| g.key == "setTimeout").unwrap();
        assert!(set_timeout.effects.iter().any(|e| matches!(
            e,
            RealmEffect::Calls { this: RealmOperand::Global, args, .. }
                if matches!(args[..], [RealmOperand::Spread(_)])
        )));
    }

    /// A runtime realm declaration names neither form.
    #[test]
    fn the_timer_forms_are_host_forms_only() {
        let fx: Vec<RealmEffect> = serde_json::from_str(
            r#"[{"calls":{"callee":{"root":{"arg":0}},"this":"global","args":[{"spread":{"root":{"rest":2}}}]}}]"#,
        )
        .unwrap();
        let err = super::super::validate_effects("t", &fx, &|_| true).unwrap_err();
        assert!(err.contains("global is a host-surface form"), "{err}");
    }

    /// A provider ships one manifest per target; a manifest for other
    /// targets is not this link's.
    #[test]
    fn a_manifest_loads_for_its_own_targets_only() {
        let errors = load(&[fixture!("valid-native-click.json")], "web", &Realm).unwrap_err();
        assert!(
            errors.iter().any(|e| e.contains("not for target web")),
            "{errors:#?}"
        );
    }

    /// Feather's generated manifest of the day, when
    /// `PERRY_HOST_SURFACE_DRAFT` names it (not in the repo: 1.4 MB). It
    /// parses; every member is `open`, so none of its sites can be proven.
    /// The validation errors are printed for the schema diff.
    #[test]
    fn a_feather_draft_parses_and_proves_nothing() {
        let Some(path) = std::env::var_os("PERRY_HOST_SURFACE_DRAFT") else {
            return;
        };
        let text = std::fs::read_to_string(&path).unwrap();
        let s = parse(&text).unwrap();
        let open = |effects: &[RealmEffect]| matches!(effects, [RealmEffect::Open]);
        let members = s
            .objects
            .iter()
            .flat_map(|o| o.members.iter())
            .chain(s.globals.iter());
        for m in members {
            let fns = m.get.iter().chain(m.set.iter()).map(|f| &f.effects[..]);
            let effects = std::iter::once(&m.effects[..])
                .filter(|e| !e.is_empty())
                .chain(fns);
            for e in effects {
                assert!(open(e), "{}: {e:?}", m.key);
            }
        }
        if let Err(errors) = validate(&[s], &Realm) {
            eprintln!("{} validation errors", errors.len());
            for e in errors.iter().take(40) {
                eprintln!("  {e}");
            }
        }
    }

    /// One fixture per rule; each fails the load naming that rule.
    #[test]
    fn every_rule_violation_is_a_load_error() {
        for ((file, text), want) in [
            (fixture!("invalid/unknown-field.json"), "unknown field"),
            (
                fixture!("invalid/replaces-not-base.json"),
                "replaces fetch, which is no own key of",
            ),
            (
                fixture!("invalid/replaces-undeclared.json"),
                "replaces console, which this manifest does not declare",
            ),
            (
                fixture!("invalid/replaces-missing.json"),
                "perry-realm:%Global%.console: already an own key of perry-realm:%Global%",
            ),
            (
                fixture!("invalid/spread-not-last.json"),
                "spread(..) is legal only as the last argument of a calls",
            ),
            (
                fixture!("invalid/format.json"),
                "expected \"host-surface-v1\"",
            ),
            (
                fixture!("invalid/provider-realm.json"),
                "is not a provider name",
            ),
            (
                fixture!("invalid/prefixed-object-name.json"),
                "a declared name is local",
            ),
            (
                fixture!("invalid/duplicate-object.json"),
                "is declared twice",
            ),
            (
                fixture!("invalid/duplicate-member.json"),
                "key is declared twice",
            ),
            (
                fixture!("invalid/placement.json"),
                "is not `I`, `I.prototype` or `I.instance`",
            ),
            (
                fixture!("invalid/parent-missing.json"),
                "missing field `parent`",
            ),
            (
                fixture!("invalid/parent-unresolved.json"),
                "parent test-dom:CharacterData.prototype does not resolve",
            ),
            (
                fixture!("invalid/parent-cycle.json"),
                "parent chain is a cycle",
            ),
            (
                fixture!("invalid/incomplete-object.json"),
                "complete is false",
            ),
            (
                fixture!("invalid/incomplete-realm.json"),
                "realm.complete is false",
            ),
            (
                fixture!("invalid/realm-global-unknown.json"),
                "realm.global test-dom:Frame: no object",
            ),
            (
                fixture!("invalid/globals-without-extends.json"),
                "which `extends` does not name",
            ),
            (
                fixture!("invalid/extends-unused.json"),
                "but the manifest adds no key to it",
            ),
            (
                fixture!("invalid/extends-unknown.json"),
                "which is no object of another provider",
            ),
            (
                fixture!("invalid/global-realm-key.json"),
                "already an own key of perry-realm:%Global%",
            ),
            (
                fixture!("invalid/binding-mismatch.json"),
                "does not go with abi",
            ),
            (
                fixture!("invalid/entry-mismatch.json"),
                "does not go with binding kind",
            ),
            (
                fixture!("invalid/method-without-entry.json"),
                "a method needs an entry",
            ),
            (
                fixture!("invalid/method-without-length.json"),
                "a method needs its length",
            ),
            (
                fixture!("invalid/accessor-writable.json"),
                "an accessor has no [[Writable]]",
            ),
            (
                fixture!("invalid/accessor-with-entry.json"),
                "an accessor has only get and set",
            ),
            (
                fixture!("invalid/data-without-value.json"),
                "exactly one of value (a node) and type",
            ),
            (
                fixture!("invalid/data-value-unresolved.json"),
                "value perry-realm:%Array.prototype.values% does not resolve",
            ),
            (fixture!("invalid/attributes.json"), "has bits beyond 7"),
            (fixture!("invalid/effects-empty.json"), "effects is empty"),
            (
                fixture!("invalid/effects-invalid.json"),
                "names no declared call",
            ),
            (
                fixture!("invalid/effects-unknown-native.json"),
                "is not a realm node",
            ),
            (
                fixture!("invalid/pool-unknown.json"),
                "pool(test-dom:listeners) names nothing",
            ),
            (
                fixture!("invalid/is-unknown.json"),
                "is(test-dom:SVGElement) names nothing",
            ),
            (
                fixture!("invalid/relation-unknown.json"),
                "fresh_by_tag(test-dom:svg-tags) names nothing",
            ),
            (
                fixture!("invalid/relation-duplicate-tag.json"),
                "key \"p\" is listed twice",
            ),
            (
                fixture!("invalid/relation-interface-unknown.json"),
                "interface test-dom:HTMLSpanElement has no object",
            ),
            (
                fixture!("invalid/throws-unresolved.json"),
                "throws realm:TypeError, which does not resolve",
            ),
            (
                fixture!("invalid/birth-interface-unknown.json"),
                "has no object test-dom:HTMLSpanElement.prototype",
            ),
            (
                fixture!("invalid/birth-pool-unknown.json"),
                "pool test-dom:listeners is not declared",
            ),
            (
                fixture!("invalid/birth-interfaces-and-relation.json"),
                "names exactly one of interfaces and relation",
            ),
            (
                fixture!("invalid/birth-relation-unknown.json"),
                "tag relation test-dom:svg-tags is not declared",
            ),
        ] {
            let errors = load_one((file, text)).expect_err(file);
            assert!(
                errors.iter().any(|e| e.contains(want)),
                "{file}: no error contains {want:?}: {errors:#?}"
            );
        }
    }

    /// Two providers putting the same key on the realm's global object.
    #[test]
    fn two_providers_may_not_declare_one_global() {
        let errors = load(
            &[
                fixture!("valid-native-click.json"),
                fixture!("invalid/second-provider-document.json"),
            ],
            "native-browser",
            &Realm,
        )
        .unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.contains("global document is also declared by provider test-dom")),
            "{errors:#?}"
        );
    }

    /// A slice of feather's step-2a mac draft (566 objects, 2026-11-30) as
    /// it was written: it parses; it fails validation on the spellings
    /// SCHEMA-DIFF.md lists. The same slice in those spellings loads.
    #[test]
    fn the_feather_draft_slice_shows_the_schema_diff() {
        let (file, text) = fixture!("feather-draft-slice.json");
        let parsed = parse(text).unwrap();
        assert_eq!(parsed.provider, "feather-dom");
        let errors = validate(&[parsed], &Realm).unwrap_err();
        for want in [
            "parent perry-realm:%Object.prototype% does not resolve",
            "parent perry-realm:%Function.prototype% does not resolve",
            "value perry-realm:%Array.prototype.values% does not resolve",
            "throws realm:TypeError, which does not resolve",
            "constructor: a data member needs exactly one of value (a node) and type",
            "@@toStringTag: a data member needs exactly one of value (a node) and type",
        ] {
            assert!(
                errors.iter().any(|e| e.contains(want)),
                "{file}: {want:?}: {errors:#?}"
            );
        }
        load_one(fixture!("feather-draft-slice-main.json")).unwrap();
    }
}

#[cfg(test)]
#[path = "host_surface_format_tests.rs"]
mod format_tests;
