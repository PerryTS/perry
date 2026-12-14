//! `family_reach`: per runtime family, whether the program may ever create
//! or observe a value of it (DESIGN-family-reach, as amended by its review
//! sections 9 to 12). `never` is the only actionable value. No link, codegen
//! or runtime decision reads the fact yet: it is published on
//! [`crate::ProgramFacts`] and dumped.
//!
//! A family is one install-hook group of the runtime; the list and the
//! membership of realm entries are one table,
//! `perry_runtime_manifest::families`. A family is live as soon as one rule
//! fires, and the first rule that fires is the dump's reason:
//!
//! - **L0** the solve is incomplete (aborted, widened, per unit): every
//!   family.
//! - **L1** an unknown world: interpreted code may run, a call of an unknown
//!   function value was solved, some node holds ⊤ (every undeclared built-in
//!   result, native module, FFI value and unknown global is a ⊤ origin), the
//!   global object is read under an unknown key, or a generic built-in
//!   function value was minted at a site this file does not classify: every
//!   family. A program with unknown values (three.js, tsc) has every family
//!   live; the fact says `never` only in a closed program.
//! - **L2** the solve resolved a load, store, call or construct to a realm
//!   entry of the family (member granularity: `process.argv`, not
//!   `process`), ran a declared native, minted a native function value, or
//!   holds a built-in object or holder of the family as a token.
//! - **L3** the program text names the family ([`text`]): a syntactic
//!   predicate for the same fact. It only ever adds `live`, and it does not
//!   read which bodies can run except for its computed-key part.
//! - **L4** closure: a live family requires it, or an observed entry
//!   declares the birth of one of its entries.
//!
//! The rules run inside the one solve: L2 is recorded by one-line hooks in
//! the functions that resolve a built-in receiver and key
//! (`builtins/loads.rs`, `builtins/methods.rs`, `builtins/effects.rs`,
//! `builtins.rs`, `builtins/constructors.rs`) and read from the model's own
//! token table after the fixpoint; L0, L1, L3 and L4 are read in
//! [`derive`]. The activation pass and the final pass run the same rules;
//! the published set is the final pass's.

use crate::model::{prim, BuiltinNs, Key, Model, Native, NodeId, TmplKind, Tok, TokKind, TOP};
use crate::pts::FxHashMap;
use perry_runtime_manifest::families::{self, FamilySet, RUNTIME_FAMILIES};

mod nodes;
mod text;

/// `PERRY_FACTS_FAMILY_REACH=0` (or `off`, `false`): the fact is not
/// computed and not dumped; a reader treats every family as live.
pub fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_FACTS_FAMILY_REACH").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

/// One family's verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FamilyVerdict {
    /// The family's id (`perry_runtime_manifest::families`).
    pub family: &'static str,
    pub live: bool,
    /// The first rule that fired, `<rule>:<what>`; `none` for `never`.
    pub reason: String,
}

/// The published fact: one verdict per family, in table order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FamilyReach {
    pub families: Vec<FamilyVerdict>,
    /// Diagnostics only (`PERRY_FACTS_EXPLAIN=1` or
    /// `PERRY_FACTS_FAMILY_REACH=closed`): what the fact would say were
    /// every value of the program known (the rules without L0 and L1). It
    /// names what a program in an unknown world observes anyway; it is no
    /// fact and nothing may act on it.
    pub closed: Vec<FamilyVerdict>,
    /// Diagnostics only (as `closed`): every cause that makes every family
    /// live (L0, and L1 other than calls of unknown function values), not
    /// only the first.
    pub every: Vec<String>,
    /// Diagnostics only (as `closed`): R-TOP-HOLDS, per family an unknown
    /// value may hold a value of, the first holder that brings it; or the
    /// causes that make an unknown value hold anything.
    pub top_holds: Vec<String>,
}

impl FamilyReach {
    /// Whether family `id` may be created or observed. An unknown id is
    /// live: only a `never` this fact states is a claim.
    pub fn live(&self, id: &str) -> bool {
        self.families
            .iter()
            .find(|f| f.family == id)
            .is_none_or(|f| f.live)
    }

    /// The families the fact says are never created or observed, as a set
    /// in table order.
    pub fn never(&self) -> FamilySet {
        self.families
            .iter()
            .enumerate()
            .filter(|(_, f)| !f.live)
            .fold(0, |set, (i, _)| set | (1 << i))
    }

    /// The dump's lines: `# family_reach <F> live|never reason=<rule>:<what>`.
    pub fn dump_lines(&self) -> Vec<String> {
        self.families
            .iter()
            .map(|f| {
                format!(
                    "# family_reach {} {} reason={}",
                    f.family,
                    if f.live { "live" } else { "never" },
                    f.reason.replace(['\n', '\r'], " ")
                )
            })
            .chain(self.closed.iter().map(|f| {
                format!(
                    "# family_reach_closed {} {} reason={}",
                    f.family,
                    if f.live { "live" } else { "never" },
                    f.reason.replace(['\n', '\r'], " ")
                )
            }))
            .chain(
                self.every
                    .iter()
                    .map(|why| format!("# family_reach_every {}", why.replace(['\n', '\r'], " "))),
            )
            .chain(
                self.top_holds
                    .iter()
                    .map(|l| format!("# family_reach_top_holds {}", l.replace(['\n', '\r'], " "))),
            )
            .collect()
    }
}

/// What the hooks recorded during one solve (`Model::family_reach`).
#[derive(Default)]
pub(crate) struct State {
    /// The fact is computed (the switch is on and the solve is whole-program).
    pub(crate) on: bool,
    live: FamilySet,
    why: Vec<Option<String>>,
    /// An L1 event a hook saw.
    all: Option<String>,
    /// R-TOP-HOLDS: the realm entries a ⊤ origin may make values of
    /// ([`TopBound::Entry`]) and the realm holders it may hand out
    /// ([`TopBound::Holder`]).
    top_entries: crate::pts::FxHashSet<&'static str>,
    top_holders: crate::pts::FxHashSet<&'static str>,
    /// R-TOP-HOLDS: the realm entries whose program calls make a ⊤
    /// ([`TopBound::Call`]), and the operands of each call of an IPC-birthing
    /// one (`ipc_birth`) with whether it spreads.
    top_call_entries: crate::pts::FxHashSet<&'static str>,
    ipc_calls: Vec<(Vec<crate::model::NodeId>, bool)>,
    /// R-TOP-HOLDS: the ⊤ origins no rule bounds (`file:line`): the first,
    /// or with the closed-world diagnostic every distinct one.
    top_unbounded: Vec<String>,
    /// Diagnostic: per unbounded origin site, how often and the first
    /// distinct reasons (`note_unbounded_why`).
    top_unbounded_whys: crate::pts::FxHashMap<String, (u32, Vec<String>)>,
    /// R-TOP-HOLDS: the escape reasons whose escaped functions only unknown
    /// code calls (a call of ⊤): their parameters hold what ⊤ holds.
    pub(crate) top_call_reasons: crate::pts::FxHashSet<u32>,
    /// The first route into the runtime's generic method dispatcher the
    /// solve resolved that no member-call site states
    /// ([`NativeDispatch::open`]).
    dispatch_open: Option<String>,
}

impl State {
    fn mark(&mut self, set: FamilySet, why: impl FnOnce() -> String) {
        let new = set & !self.live;
        if new == 0 {
            return;
        }
        if self.why.len() < RUNTIME_FAMILIES.len() {
            self.why.resize(RUNTIME_FAMILIES.len(), None);
        }
        let why = why();
        for (i, slot) in self.why.iter_mut().enumerate() {
            if new & (1 << i) != 0 {
                *slot = Some(why.clone());
            }
        }
        self.live |= new;
    }
}

/// A member of a holder that is of a family, or declares the birth of an
/// entry of one: its key, the families and the entry's name.
type Member = (&'static str, FamilySet, &'static str);

/// A prototype member by key: (the families of its holder, the families the
/// member adds, the entry).
pub(crate) type MemberKey = (FamilySet, FamilySet, &'static str);

/// What one realm entry observes.
#[derive(Clone, Copy, Default)]
struct Entry {
    /// Its own families.
    own: FamilySet,
    /// The families of what it declares born when it runs or is read as a
    /// member: its declared births that are not its own members. Empty for
    /// a holder of core (`String`, `process`): a core holder's declaration
    /// lists what any of its members may bear, and its members are observed
    /// one by one.
    births: FamilySet,
    /// The same without the exception for core holders: what the entry
    /// reaches when it is used as a value.
    reach: FamilySet,
}

/// The realm table, grouped for the rules. Built once per process from
/// `native_effects::realm()` and the family table; it holds no state of a
/// solve.
pub(crate) struct Index {
    entries: FxHashMap<&'static str, Entry>,
    /// Holder (any entry with members) -> its members of a family.
    members: FxHashMap<&'static str, Vec<Member>>,
    /// A holder of a family (a root or any entry below it) -> what observing
    /// it observes: its families and its declared births.
    holders: FxHashMap<&'static str, FamilySet>,
    /// Entry -> its [[Prototype]] (`RealmEntry::proto`).
    protos: FxHashMap<&'static str, &'static str>,
    /// Entry -> its declared births less a receiver its body never hands
    /// out (`call_births`; R-TOP-HOLDS).
    born: FxHashMap<&'static str, Vec<&'static str>>,
    /// Root -> the roots its entries' births and prototypes are under
    /// (R-TOP-HOLDS: what a value of the root reaches).
    root_next: FxHashMap<&'static str, Vec<&'static str>>,
    /// Root holder -> everything reachable below it: the families of its
    /// entries and of their declared births (the text part's closure).
    roots: FxHashMap<&'static str, FamilySet>,
    /// Object entry (a namespace, prototype or exotic object that is not a
    /// root: `process.stdin`, `process.stdio.<prototype>`) -> the families
    /// of it, its members and what they declare born, and the holders its
    /// members' births and its prototypes are under (R-TOP-HOLDS: what a
    /// value of that one object reaches, finer than its root's closure).
    objects: FxHashMap<&'static str, (FamilySet, Vec<&'static str>)>,
    /// Key -> the prototype members under that key that add a family to
    /// their holder's (`normalize` on `String.prototype`, `toLocaleString` on
    /// `Date.prototype`): the holder's own families (empty for core: its
    /// values exist in every program), what the member adds, the entry.
    member_keys: FxHashMap<&'static str, Vec<MemberKey>>,
    /// Key -> the direct members of a family's namespace under that key
    /// (`floor` of `Math`: lowering can drop the namespace's name).
    namespace_keys: FxHashMap<&'static str, (FamilySet, &'static str)>,
    /// Every member of a family (or producer of one) on a core prototype.
    computed: Vec<(FamilySet, &'static str)>,
    string_proto: Vec<Member>,
    number_proto: Vec<Member>,
    bigint_proto: Vec<Member>,
    array_proto: Vec<Member>,
    function_proto: Vec<Member>,
    object_proto: Vec<Member>,
}

/// The families of realm entry `name`; a name the family table does not
/// classify is every family (the realm test keeps that set empty).
fn families_of(name: &str) -> FamilySet {
    families::entry_families(name).unwrap_or_else(families::all_families)
}

/// `Holder.key` -> (`Holder`, `key`); `None` for a name without a member
/// key (a root, a symbol-keyed member).
fn split_member(name: &'static str) -> Option<(&'static str, &'static str)> {
    let name = name
        .strip_suffix(".<get>")
        .or_else(|| name.strip_suffix(".<set>"))
        .unwrap_or(name);
    if name.ends_with(']') || name.ends_with('%') {
        return None;
    }
    let (holder, key) = name.rsplit_once('.')?;
    // `node:path.posix` is a module, not member `posix` of `node:path`.
    (families::entry_module(name).is_none_or(|module| {
        name.strip_prefix("node:")
            .is_none_or(|rest| rest.len() > module.len())
    }))
    .then_some((holder, key))
}

/// Entries that hold every global: naming one names no family by itself.
fn is_global_holder(name: &str) -> bool {
    matches!(name, "%Global%" | "globalThis" | "global")
}

/// The receiver a bound native method (`provider = bound_method`: the
/// function object the runtime calls through `BOUND_METHOD_FUNC_PTR`) holds
/// as its first capture, when a call of it can never hand that receiver out:
/// its body's declared effects are closed (no `open`) and read no `this`, so
/// the receiver is in no result, no throw and no store of the call.
/// `node:fs.existsSync` holds `node:fs.default` that way and answers a
/// boolean. The generator lists the capture among the births (the image
/// edge from the function object to its receiver); no program operation
/// reads a capture of a native function object.
fn hidden_receiver(e: &perry_hir::realm_manifest::RealmEntry) -> Option<&'static str> {
    const BODY: &str = "\"body\":\"crate::closure::BOUND_METHOD_FUNC_PTR\"";
    const CAPTURE: &str = "\"captures\":[{\"kind\":\"reference\",\"value\":\"";
    if e.effects.is_empty() || !e.facts.contains(BODY) {
        return None;
    }
    let effects = format!("{:?}", e.effects);
    if effects.contains("Open") || effects.contains("root: This") {
        return None;
    }
    let at = e.facts.find(CAPTURE)? + CAPTURE.len();
    let receiver = &e.facts[at..at + e.facts[at..].find('"')?];
    e.births.iter().copied().find(|b| *b == receiver)
}

/// What a call of realm entry `e` may make or hand out: its declared births
/// less a receiver it never hands out (`hidden_receiver`).
pub(crate) fn call_births(e: &perry_hir::realm_manifest::RealmEntry) -> Vec<&'static str> {
    let hidden = hidden_receiver(e);
    e.births
        .iter()
        .copied()
        .filter(|b| Some(*b) != hidden)
        .collect()
}

pub(crate) fn index() -> &'static Index {
    static INDEX: std::sync::OnceLock<Index> = std::sync::OnceLock::new();
    INDEX.get_or_init(|| {
        use perry_hir::realm_manifest::RealmKind;
        let realm = crate::native_effects::realm();
        let mut ix = Index {
            entries: Default::default(),
            members: Default::default(),
            holders: Default::default(),
            protos: realm
                .iter()
                .filter_map(|e| Some((e.name, e.proto?)))
                .collect(),
            born: realm.iter().map(|e| (e.name, call_births(e))).collect(),
            root_next: Default::default(),
            roots: Default::default(),
            objects: Default::default(),
            member_keys: Default::default(),
            namespace_keys: Default::default(),
            computed: Vec::new(),
            string_proto: Vec::new(),
            number_proto: Vec::new(),
            bigint_proto: Vec::new(),
            array_proto: Vec::new(),
            function_proto: Vec::new(),
            object_proto: Vec::new(),
        };
        // A member of `parent` (structure, not something it bears).
        let child = |parent: &str, name: &str| {
            name.strip_prefix(parent)
                .is_some_and(|rest| rest.starts_with(['.', '[']))
        };
        for e in realm {
            let own = families_of(e.name);
            let reach = if is_global_holder(e.name) {
                0
            } else {
                e.births
                    .iter()
                    .filter(|b| !is_global_holder(b) && !child(e.name, b))
                    .fold(0, |set, b| set | families_of(b))
            };
            let core_holder = families_of(families::entry_root(e.name)) == 0
                && families::entry_module(e.name).is_none()
                && matches!(
                    e.kind,
                    RealmKind::Constructor
                        | RealmKind::Namespace
                        | RealmKind::Prototype
                        | RealmKind::Exotic
                );
            let births = if core_holder { 0 } else { reach };
            ix.entries.insert(e.name, Entry { own, births, reach });
        }
        // The global namespace objects (`Math`, `JSON`, `Intl`): lowering
        // can keep a read of a member of one as a read off the global scope.
        let namespaces: crate::pts::FxHashSet<&'static str> = realm
            .iter()
            .filter(|e| {
                matches!(e.kind, RealmKind::Namespace)
                    && families::entry_root(e.name) == e.name
                    && families::entry_module(e.name).is_none()
            })
            .map(|e| e.name)
            .collect();
        for e in realm {
            let Entry { own, reach, .. } = ix.entries[e.name];
            let root = families::entry_root(e.name);
            let root_own = families_of(root);
            let of_family = root_own != 0 || families::entry_module(e.name).is_some();
            *ix.roots.entry(root).or_default() |= own | reach;
            if of_family && own | reach != 0 {
                // A holder of a family: observing it observes the family
                // and what it declares born.
                ix.holders.insert(e.name, own | reach);
            }
            let Some((holder, key)) = split_member(e.name) else {
                continue;
            };
            if own | reach == 0 {
                continue;
            }
            ix.members
                .entry(holder)
                .or_default()
                .push((key, own | reach, e.name));
            // A prototype member that is of a family its holder is not, or
            // bears one. A prototype's values exist without the holder being
            // named, so the member's key is all the text has of it; a static
            // member (`process.on`, `Intl.Segmenter`) needs its holder named,
            // which the text rule's structural part observes.
            let beyond = (own | reach) & !root_own;
            let prototype = holder.contains(".prototype") || holder.starts_with('%');
            if beyond != 0 && prototype && families::entry_module(e.name).is_none() {
                ix.member_keys
                    .entry(key)
                    .or_default()
                    .push((root_own, beyond, e.name));
                // A core prototype's values are present in every program.
                if root_own == 0 {
                    ix.computed.push((beyond, e.name));
                }
            }
            if holder == root && namespaces.contains(root) && root_own != 0 {
                let slot = ix.namespace_keys.entry(key).or_insert((0, e.name));
                slot.0 |= own | reach;
            }
        }
        for e in realm {
            let root = families::entry_root(e.name);
            let next: Vec<&'static str> = call_births(e)
                .into_iter()
                .chain(e.proto)
                .map(families::entry_root)
                .filter(|&r| r != root)
                .collect();
            if !next.is_empty() {
                let v = ix.root_next.entry(root).or_default();
                for r in next {
                    if !v.contains(&r) {
                        v.push(r);
                    }
                }
            }
        }
        // Object entries: an object below its root is closed over its own
        // members (the names under it) and what they declare born and
        // inherit, each birth under its own object when it is one, else
        // under its root.
        let objects: crate::pts::FxHashSet<&'static str> = realm
            .iter()
            .filter(|e| {
                matches!(
                    e.kind,
                    RealmKind::Namespace | RealmKind::Prototype | RealmKind::Exotic
                ) && families::entry_root(e.name) != e.name
                    && families::entry_module(e.name).is_none()
            })
            .map(|e| e.name)
            .collect();
        let mut sorted: Vec<&perry_hir::realm_manifest::RealmEntry> = realm.iter().collect();
        sorted.sort_unstable_by_key(|e| e.name);
        for &o in &objects {
            let mut set: FamilySet = 0;
            let mut next: Vec<&'static str> = Vec::new();
            let start = sorted.partition_point(|e| e.name < o);
            for e in sorted[start..].iter().take_while(|e| e.name.starts_with(o)) {
                if e.name != o && !child(o, e.name) {
                    continue;
                }
                let x = ix.entries[e.name];
                set |= x.own | x.reach;
                for b in call_births(e).into_iter().chain(e.proto) {
                    if b == o || child(o, b) {
                        continue;
                    }
                    let to = if objects.contains(b) {
                        b
                    } else {
                        families::entry_root(b)
                    };
                    if !next.contains(&to) {
                        next.push(to);
                    }
                }
            }
            ix.objects.insert(o, (set, next));
        }
        let of = |ix: &Index, holder: &str| ix.members.get(holder).cloned().unwrap_or_default();
        ix.string_proto = of(&ix, "String.prototype");
        ix.number_proto = of(&ix, "Number.prototype");
        ix.bigint_proto = of(&ix, "BigInt.prototype");
        ix.array_proto = of(&ix, "Array.prototype");
        ix.function_proto = of(&ix, "Function.prototype");
        ix.object_proto = of(&ix, "Object.prototype");
        ix
    })
}

impl Index {
    /// What a mention of holder `root` as a value observes: every entry
    /// below it and what they declare born.
    pub(crate) fn root(&self, root: &str) -> FamilySet {
        self.roots.get(root).copied().unwrap_or(0)
    }

    /// The families a computed key in a body that is not walked makes live.
    #[cfg(test)]
    pub(crate) fn computed_families(&self) -> FamilySet {
        self.computed.iter().fold(0, |set, (s, _)| set | s)
    }

    /// What running or reading entry `name` observes.
    pub(crate) fn entry(&self, name: &str) -> Option<FamilySet> {
        self.entries.get(name).map(|e| e.own | e.births)
    }

    /// What member `key` of entry `holder` observes, own or inherited
    /// through the realm's prototype chain (`performance.now` is
    /// `Performance.prototype.now`); `None`: no declared member.
    pub(crate) fn member(&self, holder: &str, key: &str) -> Option<FamilySet> {
        let mut holder = holder;
        for _ in 0..8 {
            if let Some(set) = self.entry(&format!("{holder}.{key}")) {
                return Some(set);
            }
            holder = self.protos.get(holder)?;
        }
        None
    }

    /// What naming entry `name` as a constructed class, a type or an
    /// operand observes: its families and what it declares born.
    pub(crate) fn named(&self, name: &str) -> Option<FamilySet> {
        self.entries.get(name).map(|e| e.own | e.reach)
    }
}

/// The name of family set `set`'s first family (for a reason).
fn first_name(set: FamilySet) -> &'static str {
    RUNTIME_FAMILIES
        .get(set.trailing_zeros() as usize)
        .map_or("?", |f| f.id)
}

// ------------------------------------------------------------- L2 hooks

/// The member of `members` key `key` may name.
fn observe_members(m: &mut Model, members: &'static [Member], key: Key) {
    // An element or iteration key names no member.
    if members.is_empty() || m.is_elem_key(key) || m.is_iter_key(key) {
        return;
    }
    for &(k, set, entry) in members {
        if set & !m.family_reach.live == 0 {
            continue;
        }
        let named = match key {
            Key::Named(a) => m.atoms[a as usize] == k,
            Key::Any(_) => m.key_may_name_str(key, k),
        };
        if named {
            m.family_reach.mark(set, || match key {
                Key::Named(_) => format!("L2:{entry}"),
                Key::Any(_) => format!("L2:{entry} under a computed key"),
            });
        }
    }
}

fn observe_holder(m: &mut Model, holder: &str, key: Key) {
    let ix = index();
    if let Some(&set) = ix.holders.get(holder) {
        m.family_reach.mark(set, || format!("L2:{holder}"));
    }
    if let Some(members) = ix.members.get(holder) {
        observe_members(m, members, key);
    }
}

/// The realm holder whose members a built-in object made by a declaration
/// or a hand-written model reads (`TmplKind::BObj::what`).
fn bobj_holder(what: &str) -> std::borrow::Cow<'static, str> {
    match what {
        "TypedArray" => "%TypedArray%.prototype".into(),
        w if w.ends_with(".prototype") => w.to_owned().into(),
        w => format!("{w}.prototype").into(),
    }
}

fn observe_tok(m: &mut Model, t: Tok, key: Key) {
    let ix = index();
    let holder: std::borrow::Cow<'static, str> = match &m.toks[t as usize] {
        TokKind::Builtin(BuiltinNs::Other | BuiltinNs::GlobalThis) => {
            return observe_global(m, key)
        }
        TokKind::Builtin(_) => match m.native_shape(t) {
            Some(shape) => shape.name.into(),
            None => return,
        },
        TokKind::NativeProto(n, _) => format!("{n}.prototype").into(),
        TokKind::Obj(tm, _) => match m.tmpls[*tm as usize].kind {
            TmplKind::BObj { what, .. } => bobj_holder(what),
            TmplKind::Arr { .. } => return observe_members(m, &ix.array_proto, key),
            _ => return,
        },
        TokKind::Func(..) | TokKind::Bound(_) | TokKind::BuiltinFn(_) => {
            return observe_members(m, &ix.function_proto, key)
        }
        TokKind::ObjectProto => return observe_members(m, &ix.object_proto, key),
        _ => return,
    };
    observe_holder(m, &holder, key);
}

/// A read, write or call of global `key` off the global object.
fn observe_global(m: &mut Model, key: Key) {
    let Key::Named(a) = key else {
        if m.family_reach.all.is_none() {
            m.family_reach.all =
                Some("L1:the global object is read or written under an unknown key".into());
        }
        return;
    };
    let ix = index();
    let name = &m.atoms[a as usize];
    // A global of a family: the family and what its declaration says is
    // born. A core global names no family by itself (its members are
    // observed one by one).
    if let Some(&set) = ix.holders.get(name.as_str()) {
        let name = name.clone();
        m.family_reach.mark(set, || format!("L2:global {name}"));
    }
}

/// C1: a load, store or call resolved on receiver token `t` under `key`.
#[inline]
pub(crate) fn tok(m: &mut Model, t: Tok, key: Key) {
    if m.family_reach.on {
        observe_tok(m, t, key);
    }
}

/// C1: a load through the chain of `of` at prototype `q`.
#[inline]
pub(crate) fn chain(m: &mut Model, of: Tok, q: Tok, key: Key) {
    if m.family_reach.on {
        observe_tok(m, of, key);
        observe_tok(m, q, key);
    }
}

/// C1: a load or call on a primitive of kinds `mask` under `key`.
#[inline]
pub(crate) fn primitive(m: &mut Model, mask: u16, key: Key) {
    if !m.family_reach.on {
        return;
    }
    let ix = index();
    if mask & prim::STR != 0 {
        observe_members(m, &ix.string_proto, key);
    }
    if mask & prim::NUM != 0 {
        observe_members(m, &ix.number_proto, key);
    }
    if mask & prim::BIGINT != 0 {
        observe_members(m, &ix.bigint_proto, key);
    }
}

/// C1: a call, construct or member read on built-in namespace `ns` (member
/// `name`; `None`: the namespace itself is called or constructed).
#[inline]
pub(crate) fn namespace(m: &mut Model, ns: BuiltinNs, name: Option<&str>) {
    if !m.family_reach.on {
        return;
    }
    // A namespace no token names was reached from a lowered node, which the
    // text part classifies.
    let Some(&t) = m.tok_index.get(&TokKind::Builtin(ns)) else {
        return;
    };
    let key = match name {
        Some(n) => match m.atom_index.get(n) {
            Some(&a) => Key::Named(a),
            None => return observe_named(m, t, n),
        },
        // The holder itself: any key of it names what the call observes.
        None => return observe_named(m, t, ""),
    };
    observe_tok(m, t, key);
}

/// `observe_tok` for a member name that is no atom of the model.
fn observe_named(m: &mut Model, t: Tok, name: &str) {
    if matches!(
        m.toks[t as usize],
        TokKind::Builtin(BuiltinNs::Other | BuiltinNs::GlobalThis)
    ) {
        if let Some(&set) = index().holders.get(name) {
            m.family_reach.mark(set, || format!("L2:global {name}"));
        }
        return;
    }
    let Some(holder) = m.native_shape(t).map(|s| s.name) else {
        return;
    };
    let ix = index();
    if let Some(&set) = ix.holders.get(holder) {
        m.family_reach.mark(set, || format!("L2:{holder}"));
    }
    for &(k, set, entry) in ix.members.get(holder).map_or(&[][..], |v| v) {
        if k == name {
            m.family_reach.mark(set, || format!("L2:{entry}"));
        }
    }
}

/// C1: member `a` read directly off the intrinsic prototype of the
/// constructor global `global` names (`%TypedArray%` for the abstract one).
#[inline]
pub(crate) fn prototype(m: &mut Model, global: &str, a: crate::model::Atom) {
    if m.family_reach.on {
        observe_holder(m, &format!("{global}.prototype"), Key::Named(a));
    }
}

/// C1: a named global constructed or called by name (`new TextEncoder()`).
#[inline]
pub(crate) fn global(m: &mut Model, name: &str) {
    if !m.family_reach.on {
        return;
    }
    if let Some(&set) = index().holders.get(name) {
        m.family_reach.mark(set, || format!("L2:global {name}"));
    }
}

/// C2: declared native `entry` runs: its own family and what it declares
/// born.
#[inline]
pub(crate) fn run(m: &mut Model, entry: &'static str) {
    if !m.family_reach.on {
        return;
    }
    let Some(e) = index().entries.get(entry) else {
        return;
    };
    m.family_reach.mark(e.own, || format!("L2:{entry} runs"));
    m.family_reach.mark(e.births & !e.own, || {
        format!(
            "L4:{entry} declares the birth of a {} entry",
            first_name(e.births & !e.own)
        )
    });
}

/// The solve resolved a route into the runtime's generic method dispatcher
/// that no named member-call site states (`why`): the dispatcher fact is
/// open ([`NativeDispatch`]). The first route is the reason.
#[inline]
pub(crate) fn dispatch_route(m: &mut Model, why: impl FnOnce(&Model) -> String) {
    if m.family_reach.on && m.family_reach.dispatch_open.is_none() {
        m.family_reach.dispatch_open = Some(why(m));
    }
}

/// [`dispatch_route`] for a callee `t` bound to a call: a program body
/// (a closure, function or method, or a class constructor, which throws
/// before its body when called without `new`) enters no dispatcher; any
/// other callee (a built-in function value, a bound function, a builtin
/// namespace, a Proxy, an object) is a borrowed or reflective route.
#[inline]
pub(crate) fn callee(m: &mut Model, t: Tok) {
    if !matches!(m.toks[t as usize], TokKind::Func(..) | TokKind::ClassObj(_)) {
        dispatch_route(m, |m| format!("a call of {} as a value", m.tok_name(t)));
    }
}

/// The sites that mint the generic built-in function value
/// (`TokKind::BuiltinFn(Native::Any)`, a native with no identity and no
/// holder), by the `why` each passes to `builtins::builtin_fn`. Every one
/// of them runs under a hooked load of this file, which has the receiver
/// and the key in hand and counts the mint as every entry of that receiver
/// the key may name. A mint at any other site has no receiver here: it is
/// L1.
pub(crate) const GENERIC_MINTS: &[&str] = &[
    "array computed key",
    "builtin namespace static",
    "builtin object computed key",
    "computed key on a described chain",
    "constructor of an undescribed family",
    "described member",
    "function call/apply/bind/toString",
    "generator object member",
    "native proto / builtin fn computed key",
    "primitive computed key",
    "primitive member",
    "require.<x>",
    "TTY stdio stream own method",
    "undescribed member",
];

/// C3: the generic built-in function value is minted at site `why`.
#[inline]
pub(crate) fn generic(m: &mut Model, why: &'static str) {
    if m.family_reach.on && m.family_reach.all.is_none() && !GENERIC_MINTS.contains(&why) {
        m.family_reach.all = Some(format!(
            "L1:a generic built-in function value minted at an unclassified site ({why})"
        ));
    }
}

// ---------------------------------------------------------------- derive

/// The accumulator of [`derive`]: the first reason per family wins.
struct Verdicts {
    live: FamilySet,
    why: Vec<Option<String>>,
}

impl Verdicts {
    fn new() -> Self {
        Verdicts {
            live: 0,
            why: vec![None; RUNTIME_FAMILIES.len()],
        }
    }

    fn mark(&mut self, set: FamilySet, why: impl FnOnce() -> String) {
        let new = set & families::all_families() & !self.live;
        if new == 0 {
            return;
        }
        let why = why();
        for (i, slot) in self.why.iter_mut().enumerate() {
            if new & (1 << i) != 0 {
                *slot = Some(why.clone());
            }
        }
        self.live |= new;
    }

    fn verdicts(self) -> Vec<FamilyVerdict> {
        RUNTIME_FAMILIES
            .iter()
            .zip(self.why)
            .map(|(f, why)| FamilyVerdict {
                family: f.id,
                live: why.is_some(),
                reason: why.unwrap_or_else(|| "none".into()),
            })
            .collect()
    }

    fn full(&self) -> bool {
        self.live == families::all_families()
    }
}

/// L2 from the model's own tables: every token the solve minted is a value
/// the program may hold.
fn observe_tokens(m: &Model, v: &mut Verdicts) {
    let ix = index();
    for (t, kind) in m.toks.iter().enumerate() {
        match kind {
            TokKind::Builtin(BuiltinNs::Other | BuiltinNs::GlobalThis) => {}
            TokKind::Builtin(_) => {
                if let Some(shape) = m.native_shape(t as Tok) {
                    if let Some(&set) = ix.holders.get(shape.name) {
                        v.mark(set, || format!("L2:{} is held as a value", shape.name));
                    }
                }
            }
            TokKind::BuiltinFn(Native::Member { identity, .. }) => {
                if let Some(e) = ix.entries.get(identity) {
                    v.mark(e.own, || format!("L2:{identity} is read"));
                    v.mark(e.births & !e.own, || {
                        format!(
                            "L4:{identity} declares the birth of a {} entry",
                            first_name(e.births & !e.own)
                        )
                    });
                }
            }
            TokKind::NativeProto(n, _) => {
                let set = families::entry_families(n).unwrap_or(0);
                v.mark(set, || format!("L2:{n}.prototype is held as a value"));
            }
            // Rule R-FAM: a family summary is read as each member it denotes.
            TokKind::BuiltinFn(Native::Family(_)) => {
                for n in crate::builtins::summary_natives(m, t as Tok) {
                    let &Native::Member { identity, .. } = n else {
                        continue;
                    };
                    if let Some(e) = ix.entries.get(identity) {
                        v.mark(e.own, || format!("L2:{identity} is read (family summary)"));
                        v.mark(e.births & !e.own, || {
                            format!(
                                "L4:{identity} declares the birth of a {} entry",
                                first_name(e.births & !e.own)
                            )
                        });
                    }
                }
            }
            _ => {}
        }
    }
    for (i, tm) in m.tmpls.iter().enumerate() {
        // A birth in a body the program never runs is no birth: generation
        // made the template, the solve never activated its maker (that body
        // is live by its text, L3).
        if m.tmpl_fn
            .get(&(i as crate::model::TmplId))
            .is_some_and(|&f| m.fn_inert(f))
        {
            continue;
        }
        if let TmplKind::BObj { what, .. } = tm.kind {
            let holder = bobj_holder(what);
            let set = ix
                .holders
                .get(&*holder)
                .copied()
                .or_else(|| families::entry_families(what))
                .unwrap_or(0);
            v.mark(set, || format!("L2:a {what} is born ({})", tm.display));
        }
    }
}

/// L2, L3 and L4: what the program observes in a closed world.
fn closed_world(g: &crate::r#gen::Gen, dynamic_code: Option<&str>) -> Verdicts {
    let m = &g.m;
    let mut v = Verdicts::new();
    // `dyn_eval` is the driver's decision, an input of the solve.
    if let Some(linked) = dynamic_code {
        v.mark(families::family_bit("dyn_eval"), || {
            format!("input:{linked}")
        });
    }
    // L2.
    for (i, why) in m.family_reach.why.iter().enumerate() {
        if let Some(why) = why {
            v.mark(1 << i, || why.clone());
        }
    }
    observe_tokens(m, &mut v);
    // L3. A key of a prototype member of a family's holder counts once a
    // value of that holder can exist (the holder's family is live).
    let keys = if v.full() {
        Vec::new()
    } else {
        text::scan(g, &mut |set, why| v.mark(set, || why()))
    };
    // L4: what a live family requires.
    loop {
        let before = v.live;
        for &(holder, adds, entry) in &keys {
            if before & holder != 0 {
                v.mark(adds, || format!("L3:the key of {entry}"));
            }
        }
        for (i, f) in RUNTIME_FAMILIES.iter().enumerate() {
            if before & (1 << i) != 0 {
                for r in f.requires {
                    v.mark(families::family_bit(r), || {
                        format!("L4:required by {}", f.id)
                    });
                }
            }
        }
        if v.live == before {
            return v;
        }
    }
}

/// The closed-world diagnostic is asked for.
fn closed_requested(m: &Model) -> bool {
    m.explain || std::env::var("PERRY_FACTS_FAMILY_REACH").as_deref() == Ok("closed")
}

/// The fact, after the fixpoint. `cfg.unit`: the modules are one unit of a
/// larger program (L0). `cfg.dynamic_code`: the driver linked the
/// interpreter (an input of the solve, reported as such).
pub(crate) fn derive(g: &crate::r#gen::Gen, cfg: &crate::FactsConfig) -> FamilyReach {
    let (unit, dynamic_code, sabotage) = (
        cfg.unit,
        cfg.dynamic_code.as_deref(),
        cfg.sabotage.as_deref(),
    );
    let m = &g.m;
    let mut v = Verdicts::new();
    let diagnostic = closed_requested(m) && !unit && !m.aborted;
    let mut holds_lines = Vec::new();
    if let Some(why) = unknown_world(m, unit) {
        // R-TOP-HOLDS: a family of `TOP_HOLDS_FAMILIES` is live by L1 only
        // when an unknown value may hold a value of it (or reach the global
        // object, run interpreted code, or come from an unbounded origin).
        let bounded = top_holds_families();
        v.mark(families::all_families() & !bounded, || why.clone());
        let every = if why.starts_with("L0:") {
            Some(why)
        } else {
            every_family_cause(m, dynamic_code)
        };
        match every {
            Some(e) => {
                if diagnostic {
                    holds_lines.push(format!("every family: {e}"));
                }
                v.mark(bounded, || e)
            }
            None => match top_holds(m) {
                Ok(held) => {
                    for (set, holder) in held {
                        if diagnostic {
                            holds_lines.push(format!("{} {holder}", first_name(set)));
                        }
                        v.mark(set & bounded, || {
                            format!("L1:an unknown value may hold {holder}")
                        });
                    }
                }
                Err(e) => {
                    if diagnostic {
                        holds_lines.push(format!("every family: {e}"));
                    }
                    v.mark(bounded, || e)
                }
            },
        }
    }
    // L2, L3, L4.
    let closed = (!v.full() || diagnostic).then(|| closed_world(g, dynamic_code));
    if let Some(closed) = &closed {
        for (i, why) in closed.why.iter().enumerate() {
            if let Some(why) = why {
                v.mark(1 << i, || why.clone());
            }
        }
    }
    // Test-only negative control (`PERRY_FACTS_SABOTAGE=famreach:<family>`):
    // the fact says `never` for a family whatever the rules found.
    if let Some(family) = sabotage.and_then(|s| s.strip_prefix("famreach:")) {
        if let Some(i) = families::family_index(family) {
            v.why[i] = None;
        }
    }
    FamilyReach {
        families: v.verdicts(),
        closed: closed
            .filter(|_| diagnostic)
            .map(Verdicts::verdicts)
            .unwrap_or_default(),
        every: if diagnostic {
            every_family(m)
        } else {
            Vec::new()
        },
        top_holds: holds_lines,
    }
}

/// L0 and L1: the solve is incomplete, or the world is unknown; the first
/// rule that fires is the reason. `unit`: the modules are one unit of a
/// larger program.
fn unknown_world(m: &Model, unit: bool) -> Option<String> {
    if unit {
        Some("L0:per-unit solve".into())
    } else if m.aborted {
        Some("L0:solve aborted".into())
    } else if m.widened {
        Some("L0:solve widened".into())
    } else if m.top_calls > 0 {
        Some(format!(
            "L1:{} calls of unknown function values",
            m.top_calls
        ))
    } else if let Some(why) = &m.family_reach.all {
        Some(why.clone())
    } else {
        unknown_value(m)
    }
}

// ------------------------------------------------------------ R-TOP-HOLDS

/// Rule R-TOP-HOLDS (owner 2026-12-11): the families whose L1 verdict is
/// what an unknown value may hold, instead of every family. A ⊤ value is
/// one unknown code holds: a value that escaped to it, or one a modeled
/// origin makes. So it can be a value of family F only if an escaped token
/// or a bounded origin reaches F through the realm (members under any key,
/// prototypes, declared births). The rule is general; it is switched on
/// family by family.
pub(crate) const TOP_HOLDS_FAMILIES: &[&str] = &["temporal"];

fn top_holds_families() -> FamilySet {
    TOP_HOLDS_FAMILIES
        .iter()
        .fold(0, |set, f| set | families::family_bit(f))
}

/// What one origin of ⊤ (`Model::add_top_bounded`) may make.
#[derive(Clone, Copy, Debug)]
pub(crate) enum TopBound {
    /// A value unknown code already holds (what a call of ⊤ returns or
    /// throws, a parameter of a function only ⊤ calls, an own value of a ⊤
    /// object): it adds nothing to what ⊤ holds.
    Propagated,
    /// A value realm entry `.0` makes when it runs: its own families and its
    /// declared births.
    Entry(&'static str),
    /// A value reachable from realm holder `.0` (a root): its members under
    /// any key, their births and prototypes.
    Holder(&'static str),
    /// What a call of realm entry `.0` in the program makes: [`Entry`], less
    /// the IPC birth (`IPC_ADVANCED_BIRTH`) when no such call's options may
    /// request advanced serialization ([`State::ipc_calls`]).
    Call(&'static str),
}

/// The birth site of a ChildProcess whose IPC channel uses advanced
/// serialization (perry-runtime child_process/v8_serde.rs): the Dates its
/// 'message' listeners receive.
const IPC_ADVANCED_BIRTH: &str = "%ChildProcessAdvancedIpc%";

/// Whether realm entry `name` births the IPC birth site (spawn, exec,
/// execFile, fork): a program call of it is bounded by its options.
pub(crate) fn ipc_birth(name: &str) -> bool {
    index()
        .born
        .get(name)
        .is_some_and(|b| b.contains(&IPC_ADVANCED_BIRTH))
}

/// Record a program call of an IPC-birthing entry with operands `args`
/// (`spread`: it spreads some): its bound is [`TopBound::Call`].
pub(crate) fn ipc_call(
    m: &mut Model,
    name: &'static str,
    args: &[NodeId],
    spread: bool,
) -> TopBound {
    if m.family_reach.on {
        m.family_reach.ipc_calls.push((args.to_vec(), spread));
    }
    TopBound::Call(name)
}

/// Whether one recorded call's options may request `serialization:
/// "advanced"` (node normalizeSpawnArguments / fork: an object operand after
/// the command is the options; an array is the argument list, a function the
/// callback). An object the solve does not know, ⊤, or a `serialization`
/// value that may be "advanced" (any string, ⊤): may.
fn ipc_may_advanced(m: &Model, args: &[NodeId], spread: bool) -> bool {
    if spread {
        return true;
    }
    let key = m.atom_index.get("serialization").copied();
    let advanced = m.atom_index.get("advanced").copied();
    let may = |n: NodeId| {
        let nd = &m.nodes[n as usize];
        nd.pts.contains_tok(TOP)
            || (nd.prim & prim::STR != 0
                && (m.strs_any(nd.strs)
                    || advanced.is_some_and(|a| {
                        m.str_atoms(nd.strs).iter().any(|&x| {
                            x == a
                                || m.atom_span(x)
                                    .is_some_and(|sp| m.span_admits(&sp, &m.atoms[a as usize]))
                        })
                    })))
    };
    for &a in args.iter().skip(1) {
        let nd = &m.nodes[a as usize];
        if nd.pts.contains_tok(TOP) {
            return true;
        }
        for t in nd.pts.to_sorted() {
            match &m.toks[t as usize] {
                TokKind::Func(..) | TokKind::Bound(_) => {}
                // An Array is the argument list (`ArrayIsArray(args)`), never
                // the options: what its elements hold requests nothing.
                TokKind::Obj(tm, _)
                    if matches!(m.tmpls[*tm as usize].kind, TmplKind::Arr { .. }) => {}
                TokKind::Obj(tm, _)
                    if matches!(
                        m.tmpls[*tm as usize].kind,
                        TmplKind::Lit { .. }
                            | TmplKind::Class {
                                literal_shape: true,
                                ..
                            }
                    ) =>
                {
                    let any = [m.field_any.get(&t), m.named_any.get(&t)];
                    if any.into_iter().flatten().any(|&n| may(n)) {
                        return true;
                    }
                    if key
                        .and_then(|k| m.fields.get(&(t, k)))
                        .is_some_and(|&n| may(n))
                    {
                        return true;
                    }
                }
                _ => return true,
            }
        }
    }
    false
}

/// A ⊤ origin at `at`; `None`: no rule bounds what it holds.
#[inline]
pub(crate) fn top_origin(
    m: &mut Model,
    bound: Option<TopBound>,
    at: &'static std::panic::Location<'static>,
) {
    if m.family_reach.on {
        top_origin_slow(m, bound, at);
    }
}

#[inline(never)]
fn top_origin_slow(
    m: &mut Model,
    bound: Option<TopBound>,
    at: &'static std::panic::Location<'static>,
) {
    let s = &mut m.family_reach;
    match bound {
        Some(TopBound::Propagated) => {}
        Some(TopBound::Entry(e)) => {
            s.top_entries.insert(e);
        }
        Some(TopBound::Holder(h)) => {
            s.top_holders.insert(h);
        }
        Some(TopBound::Call(e)) => {
            s.top_call_entries.insert(e);
        }
        None => {
            let max = if s.top_unbounded.is_empty() {
                1
            } else if m.explain
                || std::env::var("PERRY_FACTS_FAMILY_REACH").as_deref() == Ok("closed")
            {
                32
            } else {
                0
            };
            let s = &mut m.family_reach;
            let file = at.file().rsplit_once("src/").map_or(at.file(), |(_, f)| f);
            let w = format!("{file}:{}", at.line());
            if s.top_unbounded.len() < max && !s.top_unbounded.contains(&w) {
                s.top_unbounded.push(w);
            }
        }
    }
}

/// Whether an unbounded origin's reason is recorded (the closed-world
/// diagnostic).
pub(crate) fn want_unbounded_why(m: &Model, bound: Option<TopBound>) -> bool {
    bound.is_none()
        && m.family_reach.on
        && std::env::var("PERRY_FACTS_FAMILY_REACH").as_deref() == Ok("closed")
}

/// Record the reason of an unbounded origin at `at` (diagnostic).
pub(crate) fn note_unbounded_why(
    m: &mut Model,
    at: &'static std::panic::Location<'static>,
    why: &str,
) {
    let file = at.file().rsplit_once("src/").map_or(at.file(), |(_, f)| f);
    let e = m
        .family_reach
        .top_unbounded_whys
        .entry(format!("{file}:{}", at.line()))
        .or_default();
    e.0 += 1;
    let w: String = why.chars().take(160).collect();
    if e.1.len() < 8 && !e.1.contains(&w) {
        e.1.push(w);
    }
}

/// The realm entry named `name`, as the table's own string.
pub(crate) fn entry_name(name: &str) -> Option<&'static str> {
    index().entries.get_key_value(name).map(|(k, _)| *k)
}

/// What the parameters of a function escaped for `reason` hold: a value ⊤
/// holds when only unknown code calls it (a call of ⊤); `None` otherwise
/// (the runtime or an opaque builtin may call it with values it makes).
pub(crate) fn param_bound(m: &Model, reason: u32) -> Option<TopBound> {
    m.family_reach
        .top_call_reasons
        .contains(&reason)
        .then_some(TopBound::Propagated)
}

/// The object entry `name` (`Index::objects`), as a holder.
pub(crate) fn object_holder(name: &str) -> Option<&'static str> {
    index().objects.get_key_value(name).map(|(k, _)| *k)
}

/// The root of a realm holder named `name` (an entry name or a root).
pub(crate) fn holder_root(name: &str) -> Option<&'static str> {
    let root = families::entry_root(name);
    index().roots.get_key_value(root).map(|(k, _)| *k)
}

/// What unknown code that holds token `t` may reach through it; `None`:
/// anything (the global object, a generic built-in function value, a
/// Proxy, a value of another unit).
pub(crate) fn tok_bound(m: &Model, t: Tok) -> Option<TopBound> {
    use crate::model::TmplKind as K;
    match &m.toks[t as usize] {
        TokKind::Builtin(BuiltinNs::Other | BuiltinNs::GlobalThis) => None,
        // process.stdin / process.stdout / process.stderr are the realm
        // entries `process.stdin` / `.stdout` / `.stderr`: unknown code
        // holding one reaches what that object's members produce and
        // inherit (`Index::objects`), not all of `process`.
        TokKind::Builtin(ns @ (BuiltinNs::Stdin | BuiltinNs::Stdout | BuiltinNs::Stderr)) => {
            let entry = match ns {
                BuiltinNs::Stdin => "process.stdin",
                BuiltinNs::Stdout => "process.stdout",
                _ => "process.stderr",
            };
            m.native_shape(t)
                .and_then(|s| holder_root(s.name))
                .or_else(|| object_holder(entry))
                .or_else(|| holder_root(entry))
                .map(TopBound::Holder)
        }
        // A method of `Object.prototype` (`o[k]` on an object whose chain
        // ends there, or one under its own key): a member of that holder.
        TokKind::Builtin(BuiltinNs::ObjectProtoMethod | BuiltinNs::ObjectProtoOwn(_)) => {
            holder_root("Object.prototype").map(TopBound::Holder)
        }
        TokKind::Builtin(_) => m
            .native_shape(t)
            .and_then(|s| holder_root(s.name))
            .map(TopBound::Holder),
        TokKind::NativeProto(n, _) => holder_root(n).map(TopBound::Holder),
        TokKind::BuiltinFn(Native::Member { identity, .. }) => Some(TopBound::Entry(identity)),
        TokKind::BuiltinFn(Native::Any) => None,
        TokKind::BuiltinFn(_) => Some(TopBound::Propagated),
        TokKind::Obj(tm, _) | TokKind::Proto(tm) | TokKind::ClassObj(tm) => {
            match m.tmpls[*tm as usize].kind {
                // A box (`members::box_chain`: own-keys arrays, `JSON.parse`
                // objects, descriptors, the `requireStack` array of a require
                // error) is an ordinary array, object or null-prototype object
                // whose own values the model holds: bounded like a program
                // object.
                K::BObj { what, .. }
                    if crate::builtins::members::box_chain(what)
                        != crate::builtins::members::BoxChain::Unknown =>
                {
                    Some(TopBound::Propagated)
                }
                // An iterator over a source (`AsyncFromSyncIterator`, an
                // array or string iterator) or an iterator result: a core
                // object whose own values (the source, `value`) the model
                // holds; its prototype chain is core.
                K::BObj { what, .. }
                    if (what == "IterResult"
                        || crate::builtins::members::bobj_family(what)
                            == crate::builtins::members::Family::Iterator)
                        && holder_root(&bobj_holder(what)).is_none() =>
                {
                    Some(TopBound::Propagated)
                }
                K::BObj { what, .. } => holder_root(&bobj_holder(what)).map(TopBound::Holder),
                _ => Some(TopBound::Propagated),
            }
        }
        TokKind::Top
        | TokKind::Func(..)
        | TokKind::Bound(_)
        | TokKind::ObjectProto
        | TokKind::ModNs(_) => Some(TopBound::Propagated),
        _ => None,
    }
}

/// The program classes in `tm`'s `extends` chain whose parent is no
/// program class: the parent values a ⊤ holder of an instance reaches.
fn parent_bounds(m: &Model, tm: crate::model::TmplId, out: &mut Vec<Option<TopBound>>) {
    let mut cur = Some(tm);
    for _ in 0..64 {
        let Some(c) = cur else { return };
        let t = &m.tmpls[c as usize];
        if let Some((module, class)) = &t.native_parent {
            out.push(
                holder_root(class)
                    .or_else(|| holder_root(&format!("node:{module}.{class}")))
                    .map(TopBound::Holder),
            );
        }
        if let Some((value, _)) = t.parent_value {
            for p in m.nodes[value as usize].pts.to_sorted() {
                if !matches!(m.toks[p as usize], TokKind::ClassObj(_)) {
                    out.push(tok_bound(m, p));
                }
            }
        }
        cur = t.parent;
    }
}

/// R-TOP-HOLDS: per family an unknown value may hold a value of, the first
/// holder that brings it. `Err`: an unknown value may hold anything (the
/// reason).
fn top_holds(m: &Model) -> Result<Vec<(FamilySet, String)>, String> {
    let ix = index();
    // The core prototypes: their values exist in every program.
    let mut roots: Vec<(&'static str, String)> = [
        "Object", "Function", "Array", "String", "Number", "BigInt", "Symbol", "Boolean", "Error",
    ]
    .iter()
    .filter_map(|r| holder_root(r).map(|k| (k, format!("core {k}"))))
    .collect();
    let mut out: Vec<(FamilySet, String)> = Vec::new();
    let mut have: FamilySet = 0;
    // The first holder per family; for a family of `TOP_HOLDS_FAMILIES`
    // every holder (the diagnostic names each).
    let bounded = top_holds_families();
    let mut add = |set: FamilySet, why: &dyn Fn() -> String, out: &mut Vec<(FamilySet, String)>| {
        let new = set & !have;
        if new != 0 {
            have |= new;
            out.push((new, why()));
        } else if set & bounded != 0 && out.len() < 64 {
            out.push((set & bounded, why()));
        }
    };
    let mut entries: Vec<(&'static str, String)> = Vec::new();
    let mut call_entries: Vec<(&'static str, String)> = Vec::new();
    let bound = |b: Option<TopBound>, why: String, roots: &mut Vec<_>, entries: &mut Vec<_>| match b
    {
        None => Err(format!("L1:an unknown value may hold anything ({why})")),
        Some(TopBound::Propagated) => Ok(()),
        Some(TopBound::Entry(e)) => {
            entries.push((e, why));
            Ok(())
        }
        Some(TopBound::Holder(h)) => {
            roots.push((h, why));
            Ok(())
        }
        Some(TopBound::Call(e)) => {
            entries.push((e, why));
            Ok(())
        }
    };
    let mut escaped: Vec<Tok> = m.escaped.keys().copied().collect();
    escaped.sort_unstable();
    // Every unbounded escaped value, named in the one reason (the first
    // decides; the rest tell the diagnostic what else is unbounded).
    let mut unbounded: Vec<String> = Vec::new();
    for t in escaped {
        match &m.toks[t as usize] {
            TokKind::BuiltinFn(Native::Family(_)) => {
                for n in crate::builtins::summary_natives(m, t) {
                    if let &Native::Member { identity, .. } = n {
                        entries.push((identity, format!("escaped {identity}")));
                    }
                }
            }
            TokKind::Obj(tm, _) | TokKind::Proto(tm) | TokKind::ClassObj(tm) => {
                let mut parents = Vec::new();
                let tmpl = &m.tmpls[*tm as usize];
                if tmpl.parent.is_some()
                    || tmpl.parent_value.is_some()
                    || tmpl.native_parent.is_some()
                {
                    parent_bounds(m, *tm, &mut parents);
                }
                for b in parents {
                    if let Err(e) = bound(
                        b,
                        format!("escaped {} (its class parent)", m.tok_name(t)),
                        &mut roots,
                        &mut entries,
                    ) {
                        unbounded.push(e);
                    }
                }
                if let Err(e) = bound(
                    tok_bound(m, t),
                    format!("escaped {}", m.tok_name(t)),
                    &mut roots,
                    &mut entries,
                ) {
                    unbounded.push(e);
                }
            }
            _ => {
                let why = match m.escaped.get(&t).and_then(|&r| m.reasons.get(r as usize)) {
                    Some(r) if tok_bound(m, t).is_none() => format!(
                        "escaped {} for: {}",
                        m.tok_name(t),
                        r.chars().take(160).collect::<String>()
                    ),
                    _ => format!("escaped {}", m.tok_name(t)),
                };
                if let Err(e) = bound(tok_bound(m, t), why, &mut roots, &mut entries) {
                    unbounded.push(e);
                }
            }
        }
    }
    if let Some(first) = unbounded.first() {
        let rest: Vec<&str> = unbounded[1..].iter().take(24).map(|e| e.as_str()).collect();
        return Err(if rest.is_empty() {
            first.clone()
        } else {
            format!(
                "{first} (also {} more: {})",
                unbounded.len() - 1,
                rest.join(" | ")
            )
        });
    }
    let s = &m.family_reach;
    let mut es: Vec<_> = s.top_entries.iter().copied().collect();
    es.sort_unstable();
    entries.extend(es.into_iter().map(|e| (e, format!("a value {e} makes"))));
    let mut cs: Vec<_> = s.top_call_entries.iter().copied().collect();
    cs.sort_unstable();
    call_entries.extend(
        cs.into_iter()
            .map(|e| (e, format!("a value a call of {e} makes"))),
    );
    let ipc_advanced = s
        .ipc_calls
        .iter()
        .any(|(args, spread)| ipc_may_advanced(m, args, *spread));
    let mut hs: Vec<_> = s.top_holders.iter().copied().collect();
    hs.sort_unstable();
    roots.extend(hs.into_iter().map(|h| (h, format!("a value of {h}"))));
    // An entry: its own families and its births; a program call's, less the
    // IPC birth its options are proven not to request.
    let calls = call_entries.into_iter().map(|(e, w)| (e, w, !ipc_advanced));
    for (e, why, no_ipc) in entries.into_iter().map(|(e, w)| (e, w, false)).chain(calls) {
        if let Some(x) = ix.entries.get(e) {
            add(x.own | x.reach, &|| why.clone(), &mut out);
        }
        for b in ix.born.get(e).map_or(&[][..], |v| &v[..]) {
            if no_ipc && *b == IPC_ADVANCED_BIRTH {
                continue;
            }
            if is_global_holder(b) {
                return Err(format!(
                    "L1:an unknown value may hold the global object ({why})"
                ));
            }
            // A birth that is an object entry (`process.stdin`, which its
            // async iterator hands out) is that object, closed over its own
            // members, not every entry under its root (`process`, whose
            // listener registrations birth a message clone).
            if let Some(r) = object_holder(b).or_else(|| holder_root(b)) {
                roots.push((r, format!("{why}: {b}")));
            }
        }
    }
    // Holders, closed over births and prototypes. A Date a runtime reader
    // makes (a structured clone, an IPC message, a native addon) is a birth
    // of the member that reads it (`births = [Date]`), so it is in this walk.
    let mut seen = crate::pts::FxHashSet::default();
    while let Some((r, why)) = roots.pop() {
        if !seen.insert(r) {
            continue;
        }
        if is_global_holder(r) {
            return Err(format!(
                "L1:an unknown value may hold the global object ({why})"
            ));
        }
        let (fams, next) = match ix.objects.get(r) {
            Some((set, next)) => (*set, &next[..]),
            None => (ix.root(r), ix.root_next.get(r).map_or(&[][..], |v| &v[..])),
        };
        add(fams, &|| why.clone(), &mut out);
        for &n in next {
            if !seen.contains(n) {
                roots.push((n, format!("{why} > {n}")));
            }
        }
    }
    Ok(out)
}

/// The causes that make an unknown value hold anything: L1 events a hook
/// saw (the global object under an unknown key, an unclassified generic
/// mint), interpreted code, an origin no rule bounds.
fn every_family_cause(m: &Model, dynamic_code: Option<&str>) -> Option<String> {
    if let Some(why) = &m.family_reach.all {
        return Some(why.clone());
    }
    if m.interp_runs || m.dyn_eval.is_some() {
        return Some("L1:interpreted code may run".into());
    }
    // Code beside the program may name the realm (`Model::realm_nameable`).
    if m.realm_held {
        return Some("L1:unknown code holds the realm".into());
    }
    if let Some(linked) = dynamic_code {
        return Some(format!("L1:dynamic code is linked ({linked})"));
    }
    m.family_reach
        .top_unbounded
        .first()
        .map(|at| format!("L1:an unknown value no rule bounds is made at {at}"))
}

/// Every L1 cause other than calls of unknown function values (the
/// diagnostic `family_reach_every` lines).
fn every_family(m: &Model) -> Vec<String> {
    m.family_reach
        .all
        .iter()
        .cloned()
        .chain(unknown_value(m))
        .chain(m.family_reach.top_unbounded.iter().map(|at| {
            match m.family_reach.top_unbounded_whys.get(at) {
                Some((n, w)) => format!(
                    "R-TOP-HOLDS unbounded origin at {at} n={n} whys: {}",
                    w.join(" | ")
                ),
                None => format!("R-TOP-HOLDS unbounded origin at {at}"),
            }
        }))
        .collect()
}

/// Whether the program's routes into the runtime's generic method
/// dispatcher (the `js_native_call_method` tower, the native arms of the
/// closure calls and every redispatch) are all stated (DESIGN-native-
/// dispatch §2, PR 1). A dispatcher obligation is owned by its site:
/// [`crate::SiteFacts::dispatch_obligation`]. No link, codegen or runtime
/// decision reads this fact yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NativeDispatch {
    /// `None`: complete. Every route into the dispatcher is a named member
    /// call at a site of the program, on receivers the solve knows (no ⊤),
    /// and each such site states its obligation. `Some(why)`: a route no
    /// site states may run (the first rule that fires): every stage is
    /// live. Completeness is no emptiness: it says which obligations exist,
    /// not which stage answers them.
    pub open: Option<String>,
}

impl NativeDispatch {
    pub fn complete(&self) -> bool {
        self.open.is_none()
    }

    /// The dump's line: `# native_dispatch complete` or
    /// `# native_dispatch open reason=<rule>`.
    pub fn dump_line(&self) -> String {
        match &self.open {
            None => "# native_dispatch complete".to_owned(),
            Some(why) => format!(
                "# native_dispatch open reason={}",
                why.replace(['\n', '\r'], " ")
            ),
        }
    }
}

/// The dispatcher fact, after the fixpoint (computed where `family_reach`
/// is). O0/O1: `family_reach`'s L0 and L1. O2: the native-extern
/// assumption (the externs' own routes are not modeled). O3: a route the
/// solve resolved that no site states ([`dispatch_route`]). O4: a
/// HIR-specialized member op whose record states no receiver (`member_ops`).
pub(crate) fn derive_dispatch(g: &crate::r#gen::Gen, cfg: &crate::FactsConfig) -> NativeDispatch {
    let m = &g.m;
    let open = unknown_world(m, cfg.unit)
        .map(|why| format!("O1:{why}"))
        .or_else(|| {
            (!m.native_extern_fired.is_empty()).then(|| "O2:native externs are assumed".to_owned())
        })
        .or_else(|| {
            m.family_reach
                .dispatch_open
                .as_ref()
                .map(|w| format!("O3:{w}"))
        })
        .or_else(|| {
            g.member_ops
                .iter()
                .find(|o| o.recv.is_none() && o.namespace.is_none())
                .map(|o| format!("O4:{} states no receiver", o.op))
        });
    NativeDispatch { open }
}

/// L1's "some node holds ⊤": the reason, naming where. Every unknown value
/// enters the solve as ⊤ (`Model::add_top`, or an edge from the shared ⊤
/// source `Model::top_tok_node`, which holds ⊤ in every program and is no
/// value of this one).
fn unknown_value(m: &Model) -> Option<String> {
    let mut labels = std::collections::BTreeMap::<&str, (usize, usize)>::new();
    for (i, n) in m.nodes.iter().enumerate() {
        if i as u32 != m.top_tok_node && n.pts.contains_tok(TOP) {
            let label = m.labels.get(i).copied().unwrap_or("?");
            labels.entry(label).or_insert((i, 0)).1 += 1;
        }
    }
    let (&label, &(first, _)) = labels.iter().next()?;
    let nodes: usize = labels.values().map(|v| v.1).sum();
    let origin = if m.explain {
        format!(": {}", m.top_origin(first as u32))
    } else {
        String::new()
    };
    let kinds: Vec<String> = labels
        .iter()
        .take(6)
        .map(|(l, (_, n))| format!("{l} x{n}"))
        .collect();
    Some(format!(
        "L1:a value is unknown ({nodes} nodes hold it, first at {label}{origin}; {})",
        kinds.join(", ")
    ))
}
