//! The host table: every loaded manifest's objects, members and globals as
//! `RealmEntry`s (HOSTSURF §2.1), its births, pools and tag relations.
//!
//! Spelling, as perry's realm table spells its own declarations: an object
//! `P` is an entry named `P` (kind `Prototype`: an object whose own keys are
//! listed, [[Prototype]] `parent`); its method `k` is the entry `P.k` (kind
//! `Method`) that `P`'s own key `k` references; its accessor `k` has the
//! entries `P.k.<get>` / `P.k.<set>`. A provider's globals are own keys of
//! `%Global%`, whose [[Prototype]] becomes `<realm.global>.prototype`; a
//! global the provider `replaces` drops perry's entry for that key. A
//! `perry-realm:X` reference is perry's `X`.
use perry_hir::realm_manifest::host_surface::{
    self as hs, HostMember, HostMemberKind, HostPrim, HostSurface, StaticRealm,
};
use perry_hir::realm_manifest::{
    RealmEffect, RealmEntry, RealmKind, RealmOperand, RealmOwn, RealmOwnValue,
};
use std::cell::Cell;

thread_local! {
    pub(super) static CURRENT: Cell<Option<&'static HostTable>> = const { Cell::new(None) };
}

/// The host part of the realm a compile's solve reads.
pub struct HostTable {
    /// Every host declaration, sorted by name.
    entries: Vec<RealmEntry>,
    /// `%Global%` with the providers' globals, when a provider extends it.
    global: Option<RealmEntry>,
    /// The keys providers declare on `%Global%` (replaced keys included).
    global_keys: Vec<&'static str>,
    pub(crate) births: Vec<Birth>,
    pub(crate) relations: Vec<Relation>,
    /// Some interface object declares its [[Construct]] (`HostConstruct`):
    /// a `super()` can make a program class instance a platform object.
    pub(crate) constructs: bool,
    /// The legacy platform objects' indexed and named properties
    /// (`host::legacy`), by the `I.prototype` of the `I.instance` that
    /// declares them, sorted.
    pub(crate) legacy: Vec<super::legacy::Legacy>,
}

/// Instances a provider creates without a program call (§1.4.3): one
/// token per interface (`protos`, each `I.prototype`), in each pool named.
pub(crate) struct Birth {
    pub name: &'static str,
    pub protos: Vec<&'static str>,
    pub pools: Vec<&'static str>,
}

/// A tag relation (§1.4.4): tag -> `I.prototype`, and the default's.
pub(crate) struct Relation {
    pub name: &'static str,
    pub map: Vec<(&'static str, &'static str)>,
    pub default: &'static str,
}

impl std::fmt::Debug for HostTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HostTable({} entries)", self.entries.len())
    }
}

pub(super) fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// Perry's name of a node a manifest spells `perry-realm:X`; a provider
/// node keeps its qualified name.
pub(crate) fn realm_name(n: &str) -> &str {
    n.strip_prefix("perry-realm:").unwrap_or(n)
}

/// Perry's own realm table as the loader checks a manifest against it.
pub struct PerryRealm;

impl StaticRealm for PerryRealm {
    fn has(&self, name: &str) -> bool {
        crate::builtins::members::static_realm_entry(name).is_some()
    }
    fn own_key(&self, name: &str, key: &str) -> bool {
        crate::builtins::members::static_realm_entry(name)
            .is_some_and(|e| e.own.iter().any(|o| o.key == key))
    }
}

/// Loads the manifests one link includes for compile target `target`
/// (`macos`, `ios`, `ios-simulator`), each with where it came from, and
/// builds the host table (leaked once per compile). Every violation is an
/// error; a manifest of another target is refused.
pub fn load(manifests: &[(&str, &str)], target: &str) -> Result<&'static HostTable, Vec<String>> {
    let surfaces = hs::load(manifests, target, &PerryRealm)?;
    Ok(Box::leak(Box::new(HostTable::build(&surfaces))))
}

impl HostTable {
    fn build(surfaces: &[HostSurface]) -> HostTable {
        let mut entries = Vec::new();
        let mut global_own = Vec::new();
        let mut global_keys = Vec::new();
        let mut replaced: Vec<&str> = Vec::new();
        let mut global_proto = None;
        let mut births = Vec::new();
        let mut relations = Vec::new();
        let mut constructs = false;
        let mut legacy = Vec::new();
        for s in surfaces {
            for o in &s.objects {
                let name = leak(o.name.clone());
                let own = o
                    .members
                    .iter()
                    .map(|m| own_member(name, m, &mut entries))
                    .collect::<Vec<_>>();
                entries.push(RealmEntry {
                    name,
                    kind: RealmKind::Prototype,
                    births: &[],
                    module: None,
                    facts: "",
                    effects: &[],
                    own: Box::leak(own.into_boxed_slice()),
                    proto: o.parent.as_deref().map(|p| leak(realm_name(p).to_string())),
                    value: None,
                });
                if let Some(c) = &o.construct {
                    entries.push(construct_entry(name, c));
                    constructs = true;
                }
                legacy.extend(super::legacy::Legacy::build(o, &mut entries));
            }
            let holder = leak(format!("{}:%Global%", s.provider));
            for g in &s.globals {
                global_keys.push(leak(g.key.clone()));
                global_own.push(own_member(holder, g, &mut entries));
            }
            for x in &s.extends {
                replaced.extend(x.replaces.iter().map(String::as_str));
            }
            if let Some(r) = &s.realm {
                global_proto = Some(leak(format!("{}.prototype", r.global)));
            }
            for (name, r) in &s.tag_relations {
                let mut map: Vec<(&'static str, &'static str)> = r
                    .map
                    .iter()
                    .map(|(tag, i)| (leak(tag.clone()), leak(format!("{i}.prototype"))))
                    .collect();
                map.sort();
                relations.push(Relation {
                    name: leak(name.clone()),
                    map,
                    default: leak(format!("{}.prototype", r.default)),
                });
            }
            for b in &s.births {
                births.push((b, s));
            }
        }
        let births = births
            .into_iter()
            .map(|(b, _)| {
                let mut protos: Vec<&'static str> = match &b.relation {
                    Some(rel) => {
                        let r = relations
                            .iter()
                            .find(|r| r.name == rel)
                            .expect("validated relation");
                        r.map.iter().map(|(_, p)| *p).chain([r.default]).collect()
                    }
                    None => b
                        .interfaces
                        .iter()
                        .map(|i| leak(format!("{i}.prototype")))
                        .collect(),
                };
                protos.sort();
                protos.dedup();
                Birth {
                    name: leak(b.name.clone()),
                    protos,
                    pools: b.pools.iter().map(|p| leak(p.clone())).collect(),
                }
            })
            .collect();
        let global = (!global_own.is_empty() || global_proto.is_some()).then(|| {
            let base = crate::builtins::members::static_realm_entry("%Global%")
                .expect("perry declares %Global%");
            let mut own: Vec<RealmOwn> = base
                .own
                .iter()
                .filter(|o| !replaced.contains(&o.key))
                .copied()
                .collect();
            own.extend(global_own);
            RealmEntry {
                own: Box::leak(own.into_boxed_slice()),
                proto: global_proto.or(base.proto),
                ..*base
            }
        });
        entries.sort_by(|a, b| a.name.cmp(b.name));
        legacy.sort_by(|a, b| a.proto.cmp(b.proto));
        HostTable {
            entries,
            global,
            global_keys,
            births,
            relations,
            constructs,
            legacy,
        }
    }

    /// Every host declaration (R-HELD (i): the held keys they name).
    pub(crate) fn entries(&self) -> &[RealmEntry] {
        &self.entries
    }

    /// The host declaration `name`, or the extended `%Global%`.
    pub(crate) fn entry(&'static self, name: &str) -> Option<&'static RealmEntry> {
        if name == "%Global%" {
            return self.global.as_ref();
        }
        self.entries
            .binary_search_by_key(&name, |e| e.name)
            .ok()
            .map(|i| &self.entries[i])
    }

    /// A provider declares `key` on the global object.
    pub(crate) fn global_key(&self, key: &str) -> bool {
        self.global_keys.contains(&key)
    }

    pub(crate) fn birth(&self, name: &str) -> Option<&Birth> {
        self.births.iter().find(|b| b.name == name)
    }

    pub(crate) fn relation(&self, name: &str) -> Option<&Relation> {
        self.relations.iter().find(|r| r.name == name)
    }

    /// The indexed and named properties the `I.instance` of prototype
    /// `proto` (`I.prototype`) declares.
    pub(crate) fn legacy(&'static self, proto: &str) -> Option<&'static super::legacy::Legacy> {
        self.legacy
            .binary_search_by_key(&proto, |l| l.proto)
            .ok()
            .map(|i| &self.legacy[i])
    }
}

/// Installs `t` as this thread's host table until the guard drops.
pub(crate) struct Installed(Option<&'static HostTable>);

pub(crate) fn install(t: Option<&'static HostTable>) -> Installed {
    Installed(CURRENT.with(|c| c.replace(t)))
}

impl Drop for Installed {
    fn drop(&mut self) {
        CURRENT.with(|c| c.set(self.0));
    }
}

/// The [[Construct]] of interface object `name` (`HostConstruct`): the
/// entry `<name>.<construct>`, as an accessor's `P.k.<get>`. Its effects
/// are the declared ones (the object made is implicit,
/// `host::effects::construct`); the illegal constructor's are
/// `returns(never)`.
fn construct_entry(name: &'static str, c: &hs::HostConstruct) -> RealmEntry {
    let effects = match c.entry {
        Some(_) => c.effects.clone(),
        None => vec![RealmEffect::Returns(RealmOperand::Never)],
    };
    RealmEntry {
        name: leak(format!("{name}.{CONSTRUCT}")),
        kind: RealmKind::Constructor,
        births: &[],
        module: None,
        facts: "",
        effects: Box::leak(effects.into_boxed_slice()),
        own: &[],
        proto: Some("Function.prototype"),
        value: None,
    }
}

/// The suffix of an interface object's [[Construct]] entry.
pub(crate) const CONSTRUCT: &str = "<construct>";

/// Own key `m` of `holder`, adding the entries its value references.
fn own_member(holder: &str, m: &HostMember, out: &mut Vec<RealmEntry>) -> RealmOwn {
    let function =
        |name: String, kind: RealmKind, effects: &[RealmEffect], out: &mut Vec<RealmEntry>| {
            let name = leak(name);
            out.push(RealmEntry {
                name,
                kind,
                births: &[],
                module: None,
                facts: "",
                effects: Box::leak(effects.to_vec().into_boxed_slice()),
                own: &[],
                proto: Some("Function.prototype"),
                value: None,
            });
            name
        };
    let value = match m.kind {
        HostMemberKind::Method | HostMemberKind::NamedGetterMethod => {
            RealmOwnValue::Reference(function(
                format!("{holder}.{}", m.key),
                RealmKind::Method,
                &m.effects,
                out,
            ))
        }
        HostMemberKind::Accessor => RealmOwnValue::Accessor {
            get: m.get.as_ref().map(|f| {
                function(
                    format!("{holder}.{}.<get>", m.key),
                    RealmKind::Getter,
                    &f.effects,
                    out,
                )
            }),
            set: m.set.as_ref().map(|f| {
                function(
                    format!("{holder}.{}.<set>", m.key),
                    RealmKind::Setter,
                    &f.effects,
                    out,
                )
            }),
        },
        HostMemberKind::Data => match (&m.value, m.value_type) {
            (Some(v), _) => RealmOwnValue::Reference(leak(realm_name(v).to_string())),
            (None, Some(HostPrim::Undefined)) => RealmOwnValue::Undefined,
            (None, Some(HostPrim::Null)) => RealmOwnValue::Null,
            (None, Some(HostPrim::Boolean)) => RealmOwnValue::Boolean,
            (None, Some(HostPrim::Number)) => RealmOwnValue::Number,
            (None, Some(HostPrim::String)) => RealmOwnValue::String,
            (None, None) => RealmOwnValue::Other,
        },
    };
    RealmOwn {
        key: leak(m.key.clone()),
        symbol: m.key.starts_with("@@"),
        unique_symbol: None,
        enumerable: m.attributes & 2 != 0,
        writable: m.kind != HostMemberKind::Accessor && m.attributes & 1 != 0,
        value,
    }
}
