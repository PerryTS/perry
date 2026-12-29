//! Design step 4: link-time ("static") ShapeIds.
//!
//! The driver names every compiler-visible class birth shape BY CONTENT —
//! the packed key names, the key count, the birth live bound, class or
//! literal prototype, and the typed masks when the class has a typed layout —
//! and assigns each distinct content one id in the static band (a
//! power-of-two band sized to the program, within the reserved
//! `perry_abi::STATIC_SHAPE_ID_COUNT` ids from `SHAPE_ID_BASE`). Equal content
//! means an equal slot layout (and the same class id), which is exactly what
//! the runtime already shares, so one id can never name two layouts. Class
//! NAMES never identify a shape: an importer's stub keys can differ from the
//! definer's (#5094), and then the two contents simply get two ids.
//!
//! Module init requests publication with a declaration containing this identity
//! and the independently planned static LayoutWord. Static publication precedes
//! dynamic by-facts canonicalization and must return the requested word.
//! Receiver stamps and guards consume LayoutWords; identities remain at seed,
//! declaration and diagnostic boundaries.
//!
//! The content of a birth comes from ONE function, [`class_birth`], which the
//! string pool uses to emit the mint and the driver's pre-pass uses (through
//! [`crate::module_birth_shapes`]) to collect every module's contents.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use crate::layout_ordinals::{StaticWord, word_cells::WordOperand};
use crate::runtime_abi::{SHAPE_ID_BASE, STATIC_SHAPE_ID_COUNT};

/// The prototype a birth shape names: the anonymous object-literal classes
/// (`__AnonShape_*`) register as plain literals (`proto_id = 0`); every other
/// compiled class names its class id.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BirthProto {
    Literal,
    Class(u32),
    /// A lazy declaration holder and its fixed parent declaration (0 = Object).
    Prototype(u32, u32),
}

/// A typed class layout's masks (#8405): part of the content, so two layouts
/// with equal keys but different slot representations get different ids.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TypedMasks {
    pub raw_f64_words: Vec<u64>,
    pub pointer_words: Vec<u64>,
}

/// One compile-time ConstFn body fact. `symbol` is the defining body's
/// stable LLVM info symbol (without `@`), never an ASLR address. The linker
/// resolves it to the one `JsFunctionInfo` for that body in every agent.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConstFnBirth {
    pub slot: u32,
    pub symbol: String,
}

/// The content of one compiler-visible birth shape.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BirthShape {
    /// NUL-terminated key names, exactly the bytes the keys array is built from.
    pub keys: Vec<u8>,
    pub key_count: u32,
    /// Live inline bound at birth (`>= key_count`).
    pub live: u32,
    pub proto: BirthProto,
    pub typed: Option<TypedMasks>,
    /// The birth representation word (charter step 5, T1;
    /// `typed_shape::class_birth_rep_in`): `F64` lanes are shape identity at
    /// runtime, so they are content here. A class born with an `F64` lane and
    /// an importer's all-`Any` stub of the same keys are two contents, and
    /// the stub never adopts the definer's id.
    pub rep: u64,
    /// Sorted, unique body symbols for SPECIAL lanes. The current class-birth
    /// collector leaves this empty; post-construction producers populate it.
    pub constfn: Vec<ConstFnBirth>,
    /// A completed class content (#11791, `static_private_class`): the
    /// private fields' storage keys, NUL-terminated, appended after `keys` as
    /// `ENTRY_PRIVATE` entries. Empty for every other content.
    pub private: Vec<u8>,
    /// A completed class content's sorted brand list (#11791). Empty for
    /// every other content.
    pub brands: Vec<u64>,
    /// Complete prototype key attributes; empty for ordinary births.
    pub attrs: Vec<u8>,
}

impl BirthShape {
    /// The facts of the declared empty ordinary layout (native row
    /// `EMPTY_ORDINARY_LAYOUT_ROW`, seeded by the runtime at agent creation):
    /// a literal with no key, no live slot, no typed lane, no rep, no
    /// ConstFn/private/brand/attribute fact. A literal whose late keys are
    /// holes of its family names those keys and is not this content.
    pub fn is_empty_ordinary(&self) -> bool {
        self.keys.is_empty()
            && self.key_count == 0
            && self.live == 0
            && matches!(self.proto, BirthProto::Literal)
            && self.typed.is_none()
            && self.rep == 0
            && self.constfn.is_empty()
            && self.private.is_empty()
            && self.brands.is_empty()
            && self.attrs.is_empty()
    }

    /// A completed (final) content: ConstFn lanes or private facts. Never an
    /// allocation's birth.
    pub fn is_completed(&self) -> bool {
        matches!(self.proto, BirthProto::Prototype(..))
            || !self.constfn.is_empty()
            || !self.private.is_empty()
            || !self.brands.is_empty()
    }

    /// A literal content without a typed layout: the runtime seed mints it
    /// from its key names and its birth rep (`js_layout_seed_plain`), the
    /// same facts the literal's own mint names, so the seed and a lazy mint
    /// are one ShapeId. Class contents are seeded by their class
    /// registration, typed ones by their typed install.
    pub fn is_seedable(&self) -> bool {
        self.proto == BirthProto::Literal && self.typed.is_none() && self.key_count != 0
    }

    /// The facts the runtime mints for this content, without the masks: a
    /// typed layout and a structural mint of the same class share them. The
    /// rep is a runtime fact, so it is part of them.
    pub(crate) fn structure(&self) -> (&[u8], u32, u32, &BirthProto, u64, &[ConstFnBirth], &[u8]) {
        (
            &self.keys,
            self.key_count,
            self.live,
            &self.proto,
            self.rep,
            &self.constfn,
            &self.attrs,
        )
    }

    /// A stable 64-bit FNV-1a over the content (never `RandomState`: the id
    /// must be identical across builds so cached objects stay valid).
    fn content_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |bytes: &[u8]| {
            for &b in bytes {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        eat(&(self.keys.len() as u64).to_le_bytes());
        eat(&self.keys);
        eat(&self.key_count.to_le_bytes());
        eat(&self.live.to_le_bytes());
        match self.proto {
            BirthProto::Literal => eat(&[0]),
            BirthProto::Class(cid) => {
                eat(&[1]);
                eat(&cid.to_le_bytes());
            }
            BirthProto::Prototype(cid, parent) => {
                eat(&[6]);
                eat(&cid.to_le_bytes());
                eat(&parent.to_le_bytes());
            }
        }
        if let Some(masks) = &self.typed {
            eat(&[2]);
            for words in [&masks.raw_f64_words, &masks.pointer_words] {
                eat(&(words.len() as u64).to_le_bytes());
                for w in words {
                    eat(&w.to_le_bytes());
                }
            }
        }
        // An all-`Any` rep adds nothing, so contents without an `F64` lane
        // keep the ids they had before the rep was content.
        if self.rep != 0 {
            eat(&[3]);
            eat(&self.rep.to_le_bytes());
        }
        // Preserve every old content hash when there is no ConstFn fact.
        // Body names, never load addresses, determine static ids.
        if !self.constfn.is_empty() {
            eat(&[4]);
            eat(&(self.constfn.len() as u32).to_le_bytes());
            for entry in &self.constfn {
                // One byte below 255 keeps every existing content hash (and so
                // every static id); a larger slot escapes through 255.
                match u8::try_from(entry.slot) {
                    Ok(b) if b != 255 => eat(&[b]),
                    _ => {
                        eat(&[255]);
                        eat(&entry.slot.to_le_bytes());
                    }
                }
                eat(&(entry.symbol.len() as u32).to_le_bytes());
                eat(entry.symbol.as_bytes());
            }
        }
        // Completed private facts (#11791); absent everywhere else, so every
        // other content keeps its hash.
        if !self.private.is_empty() || !self.brands.is_empty() {
            eat(&[5]);
            eat(&(self.private.len() as u64).to_le_bytes());
            eat(&self.private);
            eat(&(self.brands.len() as u64).to_le_bytes());
            for b in &self.brands {
                eat(&b.to_le_bytes());
            }
        }
        if !self.attrs.is_empty() {
            eat(&[7]);
            eat(&self.attrs);
        }
        h
    }

    /// The content's home slot in a band of `band` slots (a power of two):
    /// the hash folded to 32 bits, masked.
    fn home_slot(&self, band: u32) -> u32 {
        let h = self.content_hash();
        ((h ^ (h >> 32)) as u32) & (band - 1)
    }
}

/// The smallest static band: programs with up to 256 contents all share it,
/// so small programs never renumber as they grow.
pub const MIN_STATIC_BAND: u32 = 1024;

/// The size of the static band for `count` distinct contents: the next power
/// of two at or above `4 * count`, at least [`MIN_STATIC_BAND`], at most the
/// reserved `STATIC_SHAPE_ID_COUNT`. The band therefore holds its contents at
/// a load between 1/8 and 1/4 (lower at the minimum), and only changes size
/// when the count crosses a power-of-two threshold.
pub fn static_band_size(count: usize) -> u32 {
    band_size(count, 4)
}

fn band_size(count: usize, slots_per_content: usize) -> u32 {
    let want = count
        .saturating_mul(slots_per_content)
        .max(MIN_STATIC_BAND as usize)
        .checked_next_power_of_two()
        .unwrap_or(usize::MAX);
    // The upper half of the static band holds the section-ordered layout
    // ids (object model step 0, `layout_desc`).
    want.min(STATIC_SHAPE_ID_COUNT as usize / 2) as u32
}

/// Assign every distinct content a static id in a band sized to the program:
/// `SHAPE_ID_BASE + slot`, where `slot` is the content's hash reduced to
/// [`static_band_size`]`(count)` slots, with linear probing on collision over
/// the contents in sorted order (so the result depends on the SET only).
///
/// Two properties, both needed:
///
/// * **Compact.** The runtime's by-id store (`ShapeSlab`) indexes a
///   two-level directory of 32-record chunks by id, so every 32-id run that
///   holds an id allocates and touches a chunk, and every 32 K-id run a
///   directory page. Hashing over the whole 2^20 reserve gave each id its own
///   chunk (tsc: ~1.5 MB at startup, more with transparent huge pages). A
///   band of 4-8 slots per content keeps the ids within `band / 32` chunks
///   and, for any band up to 32 K ids, one directory page.
/// * **Stable.** A content keeps its id when other contents are added or
///   removed, as long as the band size is unchanged and the change does not
///   land in its probe run: an added content can only displace the contents
///   after it (in sorted order) in the run of occupied slots it joins, and at
///   a load of at most 1/4 those runs are short. The object cache (whose key
///   includes each module's `(content, id)` pairs) rebuilds exactly the
///   modules whose ids moved. When the count crosses a power-of-two
///   threshold the band doubles and every id moves once.
///
/// Every distinct content gets its OWN id (decision 16): a structural view of
/// a class and its typed layout are different content, so they never share an
/// id and a guard immediate never names two layouts. An importer's
/// structural stub with exactly the definer's facts is the definer's content
/// at runtime and uses the definer's id through [`ProgramClassShapeIds`]
/// (its own entry here is then never requested).
///
/// Contents beyond the reserve's capacity get no id (their guards load the
/// mint's id, as before step 4).
pub fn assign_static_shape_ids<'a>(
    contents: impl IntoIterator<Item = &'a BirthShape>,
) -> HashMap<BirthShape, u32> {
    let contents: BTreeSet<&BirthShape> = contents.into_iter().collect();
    let band = static_band_size(contents.len());
    assign_in_band(contents, band)
}

/// [`assign_static_shape_ids`] in a band eight times as large, for a build
/// that is edited and compiled again. At the ordinary load an edit that changes
/// a class's content takes the slot of another content once in four to eight
/// edits, and every module that names the displaced id compiles again. The
/// wider band makes that once in thirty or more; its price is a chunk of the
/// runtime's by-id store per content.
pub fn assign_sparse_static_shape_ids<'a>(
    contents: impl IntoIterator<Item = &'a BirthShape>,
) -> HashMap<BirthShape, u32> {
    let contents: BTreeSet<&BirthShape> = contents.into_iter().collect();
    let band = band_size(contents.len(), 32);
    assign_in_band(contents, band)
}

fn assign_in_band(contents: BTreeSet<&BirthShape>, band: u32) -> HashMap<BirthShape, u32> {
    let mut used = vec![false; band as usize];
    let mut ids: HashMap<BirthShape, u32> = HashMap::with_capacity(contents.len());
    for c in contents {
        if ids.len() as u32 >= band {
            break;
        }
        let mut slot = c.home_slot(band);
        while used[slot as usize] {
            slot = (slot + 1) & (band - 1);
        }
        used[slot as usize] = true;
        ids.insert(c.clone(), SHAPE_ID_BASE + slot);
    }
    ids
}

/// One class keys global's birth as the driver's pre-pass collects it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleBirth {
    /// The module's keys global (`perry_class_keys_<prefix>__<class>`).
    pub keys_global: String,
    pub class_id: u32,
    /// The module DEFINES the class (false: an imported class's stub).
    pub defined: bool,
    pub shape: BirthShape,
}

/// A class's static id as its DEFINING module assigns it (typed or plain).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DefinedClassShape {
    pub keys_global: String,
    pub shape: BirthShape,
    pub id: u32,
}

/// Decision 16: the program-wide map of each class's static id, by class id,
/// as the defining module assigns it. The driver hands each module the
/// entries it can name (its classes and imported stubs, and the producer
/// classes of its short-spread candidates), and those entries are part of the
/// module's object-cache key. A class id defined by two modules (colliding
/// ids) has no entry: its importers' guards keep their own ids.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProgramClassShapeIds(pub BTreeMap<u32, DefinedClassShape>);

impl ProgramClassShapeIds {
    pub fn from_births<'a>(
        births: impl IntoIterator<Item = &'a ModuleBirth>,
        ids: &HashMap<BirthShape, u32>,
    ) -> Self {
        let mut by_class: BTreeMap<u32, Vec<DefinedClassShape>> = BTreeMap::new();
        for b in births.into_iter().filter(|b| b.defined && b.class_id != 0) {
            if let Some(&id) = ids.get(&b.shape) {
                by_class
                    .entry(b.class_id)
                    .or_default()
                    .push(DefinedClassShape {
                        keys_global: b.keys_global.clone(),
                        shape: b.shape.clone(),
                        id,
                    });
            }
        }
        Self(
            by_class
                .into_iter()
                .filter_map(|(cid, mut v)| (v.len() == 1).then(|| (cid, v.pop().unwrap())))
                .collect(),
        )
    }

    /// The entries for `class_ids` only (one module's slice).
    pub fn restricted_to(&self, class_ids: impl IntoIterator<Item = u32>) -> Self {
        Self(
            class_ids
                .into_iter()
                .filter_map(|cid| self.0.get(&cid).map(|d| (cid, d.clone())))
                .collect(),
        )
    }

    /// The static id of a keys global of THIS module holding `shape` (whose
    /// own content was assigned `own`): the id its mint REQUESTS and its
    /// guards embed. It is the defining module's id when this is a structural
    /// stub of exactly the definer's facts (keys, count, live bound,
    /// prototype): the runtime mints the same facts for both, so they are one
    /// content, and whichever module initializes first adopts the id — the
    /// definer's typed install accepts a record of its exact facts already
    /// under it — so init order never matters and no guard misses. Else
    /// `own`. A typed stub keeps its own id: its code may rely on its own
    /// masks, which the definer's layout need not share.
    pub(crate) fn resolved_id(
        &self,
        keys_global: &str,
        class_id: u32,
        shape: &BirthShape,
        own: u32,
    ) -> u32 {
        match self.0.get(&class_id) {
            Some(d)
                if d.keys_global != keys_global
                    && shape.typed.is_none()
                    && d.shape.structure() == shape.structure() =>
            {
                d.id
            }
            _ => own,
        }
    }
}

/// The module's class ids keyed the way a class keys global names its class.
///
/// The class component uses the same injective byte encoder as the producer.
/// Keep this compiler-internal index so resolving each keys global does not
/// rescan all classes (quadratic on large bundles).
pub(crate) struct ClassIdsByKeysName(HashMap<String, u32>);

impl ClassIdsByKeysName {
    pub(crate) fn new(class_ids: &HashMap<String, u32>) -> Self {
        Self(
            class_ids
                .iter()
                .map(|(name, &id)| (crate::symbol_names::encode_identifier(name), id))
                .collect(),
        )
    }

    /// The class id a keys global's encoded class name resolves to, 0 = none.
    pub(crate) fn get(&self, encoded_class: &str) -> u32 {
        self.0.get(encoded_class).copied().unwrap_or(0)
    }

    /// The class id of the class whose keys global is `keys_global`: the
    /// defining class itself for one of this module's classes (a repeated
    /// class name gets a suffixed global, `unique_class_keys_global`, and the
    /// name-keyed map names only one of the classes), else by name.
    pub(crate) fn of_keys_global(&self, keys_global: &str, encoded_class: &str) -> u32 {
        MODULE_KEYS_CLASS_IDS
            .with(|m| m.borrow().get(keys_global).copied())
            .unwrap_or_else(|| self.get(encoded_class))
    }
}

/// One class keys global's birth, as the string pool mints it.
pub(crate) struct ClassBirth {
    /// The class id the mint names (0 = none: the birth is on the plain
    /// prototype, like a literal's).
    pub class_id: u32,
    /// Live inline bound when the class is born wide, else 0.
    pub wide_live: u32,
    /// Its content, when it is nameable.
    pub shape: Option<BirthShape>,
    /// An anonymous object-literal class (`__AnonShape_*`) or a keys global of
    /// no class: its birth names the plain prototype ([`BirthProto::Literal`]),
    /// never a class one.
    pub literal: bool,
}

/// `(keys global, packed names, field count, raw-f64 mask words, pointer mask
/// words)`, one per class keys global (`compile_module`).
pub(crate) type ClassKeysInit = (String, String, u32, Vec<u64>, Vec<u64>);

/// The birth of one class keys global: the ONE derivation both the string
/// pool's mint and the driver's content collection use.
pub(crate) fn class_birth(
    module_prefix: &str,
    entry: &ClassKeysInit,
    class_header_image_inits: &HashMap<String, (u32, u64, u32)>,
    class_birth_reps: &HashMap<String, u64>,
    class_ids: &ClassIdsByKeysName,
) -> ClassBirth {
    let (global_name, packed, field_count, _raw_mask_words, _pointer_mask_words) = entry;
    let prefix = crate::symbol_names::class_keys_prefix(module_prefix);
    let encoded_class = global_name.strip_prefix(&prefix).unwrap_or("");
    let class_id = class_ids.of_keys_global(global_name, encoded_class);
    let image = class_header_image_inits.get(global_name);
    let wide_live = match image {
        Some(&(_, _, birth_live)) if birth_live > *field_count => birth_live,
        _ => 0,
    };
    // An empty literal names the runtime's own empty shape, which the runtime
    // mints at startup before any seed or module init: it can never adopt a
    // static id (its mint would only ever by-facts hit the counter id), so it
    // is not given one.
    // A keys global whose class resolves to no class id (an imported
    // object-literal receiver stub, `__ImportedObject_*`) is minted with class
    // id 0, i.e. on the plain prototype: like a literal's, that content is
    // compile-time known, so it carries a static ordinal too and never a
    // runtime-minted word in agent-shared module state.
    let literal = encoded_class.starts_with("__AnonShape_") || class_id == 0;
    let shape = Some(BirthShape {
        keys: packed.as_bytes().to_vec(),
        key_count: *field_count,
        live: if wide_live > 0 {
            wide_live
        } else {
            *field_count
        },
        proto: if literal {
            BirthProto::Literal
        } else {
            BirthProto::Class(class_id)
        },
        typed: None,
        rep: class_birth_reps.get(global_name).copied().unwrap_or(0),
        constfn: Vec::new(),
        private: Vec::new(),
        brands: Vec::new(),
        attrs: Vec::new(),
    });
    ClassBirth {
        class_id,
        wide_live,
        shape,
        literal,
    }
}

/// The program's completed contents with their ids, as one module sees them.
/// Never changed once installed: a new set is a new `Arc`, so what is derived
/// from a set can be kept beside it (`layout_desc::methods`).
#[derive(Default)]
pub(crate) struct FinalIds {
    ids: HashMap<BirthShape, u32>,
    /// Class id -> its prototype content, from the first question on.
    prototypes: std::sync::OnceLock<HashMap<u32, (u32, BirthShape)>>,
}

impl std::ops::Deref for FinalIds {
    type Target = HashMap<BirthShape, u32>;
    fn deref(&self) -> &Self::Target {
        &self.ids
    }
}

impl FromIterator<(BirthShape, u32)> for FinalIds {
    fn from_iter<I: IntoIterator<Item = (BirthShape, u32)>>(ids: I) -> Self {
        Self {
            ids: ids.into_iter().collect(),
            prototypes: Default::default(),
        }
    }
}

impl FinalIds {
    fn prototype(&self, cid: u32) -> Option<(u32, BirthShape)> {
        self.prototypes().get(&cid).cloned()
    }

    fn prototype_classes(&self) -> Vec<u32> {
        let mut classes: Vec<u32> = self.prototypes().keys().copied().collect();
        classes.sort_unstable();
        classes
    }

    fn prototypes(&self) -> &HashMap<u32, (u32, BirthShape)> {
        self.prototypes.get_or_init(|| {
            let mut out = HashMap::new();
            for (shape, id) in &self.ids {
                if let BirthProto::Prototype(c, _) = shape.proto {
                    out.entry(c).or_insert_with(|| (*id, shape.clone()));
                }
            }
            out
        })
    }
}

pub(crate) fn final_ids() -> Arc<FinalIds> {
    MODULE_FINAL_IDS.with(|m| m.borrow().clone())
}

thread_local! {
    /// This module's own classes by keys global: the class each global was
    /// reserved for (`lower_module`). Compiler-internal; nothing of it is
    /// emitted.
    static MODULE_KEYS_CLASS_IDS: RefCell<HashMap<String, u32>> = RefCell::new(HashMap::new());
    /// This module's static id per class keys global: the id its mint
    /// requests and its guards compare as an immediate (the definer's id for
    /// a structural stub of the definer's facts, see
    /// [`ProgramClassShapeIds::resolved_id`]), with the global's birth
    /// content (the facts the id names: a resolved definer id names the same
    /// structure). Set by `compile_module` for every module (empty when the
    /// driver assigned none).
    static MODULE_CONTENT_IDS: RefCell<HashMap<BirthShape, u32>> = RefCell::new(HashMap::new());
    static MODULE_FINAL_IDS: RefCell<Arc<FinalIds>> = RefCell::new(Default::default());
    /// Final records named by this module's finalizers or class-registration
    /// mints, including class prototypes that cannot use startup literal seeds.
    static MODULE_FINAL_USES: RefCell<BTreeMap<u32, BirthShape>> = const { RefCell::new(BTreeMap::new()) };
    static MODULE_STATIC_IDS: RefCell<HashMap<String, (u32, BirthShape)>> =
        RefCell::new(HashMap::new());
    /// The seedable static ids this module's GUARDS embedded, with their
    /// content: the module's part of the program's seed set. Cleared by
    /// [`set_module_static_ids`], drained by [`take_module_static_seeds`]
    /// right after `compile_module` on the same thread.
    static MODULE_SEEDS: RefCell<BTreeMap<u32, BirthShape>> = const { RefCell::new(BTreeMap::new()) };
    /// This module's slice of the program-wide map (foreign shape globals).
    static MODULE_PROGRAM_IDS: RefCell<ProgramClassShapeIds> = RefCell::new(ProgramClassShapeIds::default());
}

/// Install the class each of this module's own class keys globals belongs to.
pub(crate) fn set_module_keys_class_ids(map: HashMap<String, u32>) {
    MODULE_KEYS_CLASS_IDS.with(|m| *m.borrow_mut() = map);
}

/// Install this module's static id maps: for each class keys global whose
/// content the driver assigned an id.
pub(crate) fn set_module_static_ids(
    module_prefix: &str,
    class_keys_init_data: &[ClassKeysInit],
    class_header_image_inits: &HashMap<String, (u32, u64, u32)>,
    class_birth_reps: &HashMap<String, u64>,
    class_ids: &HashMap<String, u32>,
    assigned: &[(BirthShape, u32)],
    program: &ProgramClassShapeIds,
) {
    let by_content: HashMap<&BirthShape, u32> = assigned.iter().map(|(c, id)| (c, *id)).collect();
    let map: HashMap<String, (u32, BirthShape)> = if by_content.is_empty() {
        HashMap::new()
    } else {
        let class_ids = &ClassIdsByKeysName::new(class_ids);
        class_keys_init_data
            .iter()
            .filter_map(|entry| {
                let birth = class_birth(
                    module_prefix,
                    entry,
                    class_header_image_inits,
                    class_birth_reps,
                    class_ids,
                );
                let shape = birth.shape.as_ref()?;
                let own = *by_content.get(shape)?;
                let id = program.resolved_id(&entry.0, birth.class_id, shape, own);
                Some((entry.0.clone(), (id, shape.clone())))
            })
            .collect()
    };
    MODULE_CONTENT_IDS.with(|m| *m.borrow_mut() = assigned.iter().cloned().collect());
    MODULE_FINAL_IDS.with(|m| {
        *m.borrow_mut() = Arc::new(
            assigned
                .iter()
                .filter(|(shape, _)| shape.is_completed())
                .cloned()
                .collect(),
        )
    });
    MODULE_STATIC_IDS.with(|m| *m.borrow_mut() = map);
    MODULE_PROGRAM_IDS.with(|m| *m.borrow_mut() = program.clone());
    MODULE_SEEDS.with(|s| s.borrow_mut().clear());
    MODULE_FINAL_USES.with(|s| s.borrow_mut().clear());
}

/// Note that a guard embeds `id` as an immediate: a seedable content joins
/// this module's seed set.
fn note_guard_id(id: u32, seed: Option<&BirthShape>) {
    if let Some(shape) = seed.filter(|s| s.is_seedable()) {
        MODULE_SEEDS.with(|s| {
            s.borrow_mut().entry(id).or_insert_with(|| shape.clone());
        });
    }
}

/// R-CLASS-KEY-CELL: a class content whose keys global holds the seed unit's
/// list cell (`string_pool::imaged_class_keys_cell`) joins this module's seed
/// set. R-CLASS-ROW: the seed unit publishes its record too, on the class's
/// prototype identity (`layout_ordinals::class_row_published`; otherwise the
/// row is list-only and the class's own mint publishes the record), and so it
/// does for a class's keyless birth content.
pub(crate) fn note_class_seed(id: u32, shape: &BirthShape) {
    debug_assert!(matches!(shape.proto, BirthProto::Class(_)));
    MODULE_SEEDS.with(|s| {
        s.borrow_mut().entry(id).or_insert_with(|| shape.clone());
    });
}

pub(crate) fn has_static_final_shapes() -> bool {
    MODULE_FINAL_IDS.with(|m| !m.borrow().is_empty())
}

pub(crate) fn disable_static_final_shapes() {
    MODULE_FINAL_IDS.with(|m| *m.borrow_mut() = Default::default());
}

/// The birth content of this module's class keys global `keys_global`, when
/// the driver assigned it a static id.
pub(crate) fn static_birth_content(keys_global: &str) -> Option<BirthShape> {
    MODULE_STATIC_IDS.with(|m| m.borrow().get(keys_global).map(|(_, s)| s.clone()))
}

/// Final ids are requested only after construction, never by allocation guards.
pub(crate) fn static_content_word(shape: &BirthShape) -> Option<StaticWord> {
    let id = MODULE_CONTENT_IDS.with(|m| m.borrow().get(shape).copied())?;
    note_guard_id(id, Some(shape));
    Some(crate::layout_ordinals::static_word(id))
}

pub(crate) fn static_final_shape_identity(shape: &BirthShape) -> Option<u32> {
    let id = MODULE_FINAL_IDS.with(|m| m.borrow().get(shape).copied())?;
    note_guard_id(id, Some(shape));
    MODULE_FINAL_USES.with(|s| {
        s.borrow_mut().insert(id, shape.clone());
    });
    Some(id)
}

/// Only final shapes named by emitted finalizers or class mints need body references.
pub(crate) fn module_final_seeds() -> Vec<(BirthShape, u32)> {
    MODULE_FINAL_USES.with(|s| {
        s.borrow()
            .iter()
            .filter(|(_, shape)| !shape.constfn.is_empty())
            .map(|(id, shape)| (shape.clone(), *id))
            .collect()
    })
}

/// Publish all seeded key atoms before startup constructs their canonical lists.
/// Structural call guards may seed a spilled layout without a literal allocator
/// descriptor. Its keys still need the same image atoms as later property sites.
pub(crate) fn module_seed_keys() -> Vec<String> {
    MODULE_SEEDS.with(|seeds| {
        seeds
            .borrow()
            .values()
            .flat_map(|shape| {
                shape
                    .keys
                    .split(|byte| *byte == 0)
                    .take(shape.key_count as usize)
                    .map(|key| String::from_utf8(key.to_vec()).expect("source key UTF-8"))
            })
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    })
}

/// Every ConstFn body the module's seed set names, as `$info` symbols.
///
/// The static shape-seed object references each of these records, so the
/// module must emit every one of them as a linkable (`hidden`) definition. A
/// shape can join the seed set through a guard (`compatible_final_layouts`)
/// without being named by a finalizer, and [`module_final_seeds`] lists only
/// the latter; requesting from this set instead keeps the seed table and the
/// emitted records in agreement by construction.
pub(crate) fn module_seed_constfn_infos() -> Vec<String> {
    MODULE_SEEDS.with(|s| {
        s.borrow()
            .values()
            .flat_map(|shape| shape.constfn.iter().map(|e| e.symbol.clone()))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    })
}

/// Drain the seed set of the module just compiled on this thread: every
/// seedable static id its guards embedded, with its content. The driver
/// persists it beside the module's cached object, so a cache hit replays the
/// same set a cold build produced.
pub fn take_module_static_seeds() -> Vec<(u32, BirthShape)> {
    MODULE_SEEDS.with(|s| std::mem::take(&mut *s.borrow_mut()).into_iter().collect())
}

/// The version of the seed sidecar's line format ([`encode_static_seed`]),
/// part of the object-cache key: an entry written in another format is a
/// miss, never a line this decoder reads as other facts (a pinned
/// `PERRY_OBJECT_CACHE_BUILD_ID` keeps the build id across compilers).
pub const STATIC_SEED_FORMAT: &str = "6";

/// One seed as a line of the object cache's sidecar:
/// `<id> <key_count> <live> <keys_hex> <rep_hex> <body_entries> <proto>`.
/// `body_entries` is `-` or comma-separated `<slot>@<symbol_hex>` pairs.
/// `keys_hex` is `-` for a class content without keys (R-CLASS-ROW).
/// `proto` is `-` for a literal, `c<class id>` for a class content.
/// ConstFn entries describe opt-in post-construction final shapes. Warm cache
/// replay preserves the same body references as a cold executable link.
pub fn encode_static_seed(id: u32, shape: &BirthShape) -> String {
    let hex: String = if shape.keys.is_empty() {
        "-".to_string()
    } else {
        shape.keys.iter().map(|b| format!("{b:02x}")).collect()
    };
    let bodies = if shape.constfn.is_empty() {
        "-".to_string()
    } else {
        shape
            .constfn
            .iter()
            .map(|entry| {
                let symbol: String = entry
                    .symbol
                    .as_bytes()
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                format!("{}@{symbol}", entry.slot)
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    let proto = match shape.proto {
        BirthProto::Class(cid) => format!("c{cid}"),
        _ => "-".to_string(),
    };
    format!(
        "{id} {} {} {hex} {:#x} {bodies} {proto}",
        shape.key_count, shape.live, shape.rep
    )
}

/// Decode the exact current sidecar format. A missing body field, malformed
/// symbol, unsorted/duplicate slot, or SPECIAL/metadata mismatch is a miss.
pub fn decode_static_seed(line: &str) -> Option<(u32, BirthShape)> {
    let mut it = line.split_ascii_whitespace();
    let id = it.next()?.parse().ok()?;
    let key_count = it.next()?.parse().ok()?;
    let live = it.next()?.parse().ok()?;
    let hex = it.next()?;
    let rep = u64::from_str_radix(it.next()?.strip_prefix("0x")?, 16).ok()?;
    let bodies = it.next()?;
    let proto = match it.next()? {
        "-" => BirthProto::Literal,
        class => BirthProto::Class(class.strip_prefix('c')?.parse().ok()?),
    };
    let hex = match (hex, &proto) {
        ("-", BirthProto::Class(_)) if key_count == 0 => "",
        ("-", _) => return None,
        (hex, _) => hex,
    };
    if it.next().is_some() || hex.len() % 2 != 0 {
        return None;
    }
    if !matches!(proto, BirthProto::Literal) && bodies != "-" {
        return None;
    }
    let keys = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    let constfn = if bodies == "-" {
        Vec::new()
    } else {
        let mut entries = Vec::new();
        for text in bodies.split(',') {
            let (slot, encoded) = text.split_once('@')?;
            let slot: u32 = slot.parse().ok()?;
            if slot >= key_count || encoded.is_empty() || encoded.len() % 2 != 0 {
                return None;
            }
            if entries
                .last()
                .is_some_and(|entry: &ConstFnBirth| entry.slot >= slot)
            {
                return None;
            }
            let bytes = (0..encoded.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&encoded[i..i + 2], 16).ok())
                .collect::<Option<Vec<u8>>>()?;
            let symbol = String::from_utf8(bytes).ok()?;
            if !symbol
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.$".contains(&b))
            {
                return None;
            }
            // A body past word 0 has no bit in `rep`: the entry is its lane.
            if slot < 32 && (rep >> (slot * 2)) & 3 != 3 {
                return None;
            }
            entries.push(ConstFnBirth { slot, symbol });
        }
        entries
    };
    // A `11` lane without a body entry is an I32 lane (`field_rep`: a `11`
    // lane outside the ConstFn mask is I32 at rest), so a body needs a `11`
    // lane (checked above) but a `11` lane does not need a body.
    Some((
        id,
        BirthShape {
            keys,
            key_count,
            live,
            proto,
            typed: None,
            rep,
            constfn,
            private: Vec::new(),
            brands: Vec::new(),
            attrs: Vec::new(),
        },
    ))
}

/// The static id a GUARD compares against for the class whose keys global is
/// `keys_global`, when the driver assigned one and the global belongs to this
/// module. A literal content joins the module's seed set.
pub(crate) fn static_layout_word_for_keys_global(keys_global: &str) -> Option<StaticWord> {
    MODULE_STATIC_IDS.with(|m| {
        let m = m.borrow();
        let (id, shape) = m.get(keys_global)?;
        if !shape.constfn.is_empty() {
            return None;
        }
        note_guard_id(*id, Some(shape));
        Some(crate::layout_ordinals::static_word(*id))
    })
}

/// A contained receiver proof proves offsets, not a function body's invariant.
/// An inherited method can receive a subclass layout: match the key at this
/// slot across completed contents instead of treating allocation class as the
/// only possible receiver. Such boxed stores must use the checked slot funnel.
pub(crate) fn slot_may_be_constfn(keys_global: &str, slot: u32) -> bool {
    let birth = MODULE_STATIC_IDS.with(|m| m.borrow().get(keys_global).map(|(_, s)| s.clone()));
    let Some(birth) = birth else {
        return false;
    };
    let name = birth.keys.split(|&b| b == 0).nth(slot as usize);
    MODULE_FINAL_IDS.with(|m| {
        m.borrow().keys().any(|s| {
            s.constfn.iter().any(|i| i.slot as u32 == slot)
                && s.keys.split(|&b| b == 0).nth(slot as usize) == name
        })
    })
}

/// Does any completed shape hold a constant function at `slot` under the key
/// `key`? The family-layout twin of `slot_may_be_constfn`: a family class's
/// birth keys are not in constructor order, so the key names the slot.
pub(crate) fn key_may_be_constfn_at(key: &str, slot: u32) -> bool {
    MODULE_FINAL_IDS.with(|m| {
        m.borrow().keys().any(|s| {
            s.constfn.iter().any(|i| i.slot as u32 == slot)
                && s.keys.split(|&b| b == 0).nth(slot as usize) == Some(key.as_bytes())
        })
    })
}

/// Does any completed shape of the program name `body` (a JS body symbol) in
/// a ConstFn lane? Such a body is the target of static method-lane calls.
pub(crate) fn body_has_constfn_lane(body: &str) -> bool {
    let info = crate::fn_info::info_symbol(body);
    MODULE_FINAL_IDS.with(|m| {
        m.borrow()
            .keys()
            .any(|s| s.constfn.iter().any(|e| e.symbol == info))
    })
}

/// Guard-only compatible completed identities. Allocation suppliers continue
/// returning the ordinary birth id. Match all structural facts and preserve
/// every base representation; a written SPECIAL slot cannot use a raw store.
pub(crate) fn compatible_final_layout_words(
    expected: &str,
    written_slots: &[u32],
) -> Vec<StaticWord> {
    let mut ids: Vec<StaticWord> = compatible_final_layouts(expected, written_slots)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    ids.dedup();
    ids
}

/// [`compatible_final_layout_words`] with each id's content, sorted by id. Every
/// returned id joins the module's seed set exactly as a guard immediate does.
pub(crate) fn compatible_final_layouts(
    expected: &str,
    written_slots: &[u32],
) -> Vec<(StaticWord, BirthShape)> {
    let Some(expected) = WordOperand::parse(expected) else {
        return Vec::new();
    };
    let birth = MODULE_STATIC_IDS
        .with(|m| {
            m.borrow()
                .values()
                .find(|(id, _)| expected.is(crate::layout_ordinals::static_word(*id)))
                .map(|(_, s)| s.clone())
        })
        .or_else(|| {
            MODULE_PROGRAM_IDS.with(|m| {
                m.borrow()
                    .0
                    .values()
                    .find(|d| expected.is(crate::layout_ordinals::static_word(d.id)))
                    .map(|d| d.shape.clone())
            })
        });
    let Some(birth) = birth else {
        return Vec::new();
    };
    // A completed private content (#11791) may add lanes past the birth keys
    // (its private fields' slots): the birth's slots keep the birth's lanes.
    let birth_lanes = if birth.key_count >= 32 {
        u64::MAX
    } else {
        (1u64 << (2 * birth.key_count)) - 1
    };
    let candidates: Vec<(BirthShape, u32)> = MODULE_FINAL_IDS.with(|m| {
        m.borrow()
            .iter()
            .filter_map(|(shape, &id)| {
                let ordinary_rep = shape
                    .constfn
                    .iter()
                    .filter(|entry| entry.slot < 32)
                    .fold(shape.rep, |rep, entry| rep & !(3u64 << (2 * entry.slot)));
                let ordinary_rep = if shape.private.is_empty() {
                    ordinary_rep
                } else {
                    ordinary_rep & birth_lanes
                };
                (shape.keys == birth.keys
                    && shape.key_count == birth.key_count
                    && shape.live == birth.live
                    && shape.proto == birth.proto
                    && ordinary_rep == birth.rep
                    && !shape
                        .constfn
                        .iter()
                        .any(|i| written_slots.contains(&(i.slot as u32))))
                .then(|| (shape.clone(), id))
            })
            .collect()
    });
    let mut out = Vec::new();
    for (shape, id) in candidates {
        note_guard_id(id, Some(&shape));
        out.push((crate::layout_ordinals::static_word(id), shape));
    }
    crate::layout_ordinals::sort_by_number(&mut out, |(id, _)| *id);
    out.dedup_by_key(|(id, _)| *id);
    out
}

/// The static supplier of a loop region (DESIGN §4.1): the static id of
/// `keys_global` and the inline slot of each of `keys` in the birth shape
/// that id names, when every key is an inline data slot the region word can
/// carry. The runtime packs a region word from the SHAPE (`region_loop_pack`:
/// first match among the inline keys, `slot < 32`); a birth shape's facts are
/// its keys in slot order with every key inline (`live >= key_count`), a
/// data summary, no holes and generation 0, so the slots follow from the
/// keys alone and this is the word the runtime would publish for the id.
/// `None` (the region keeps its learned supplier alone) when a key is not an
/// inline key of the birth shape, or when a key in `boxed_mask` (a bare
/// store of a value not proven a canonical double) sits on a non-`Any` lane
/// of the birth rep: the runtime's pack refuses that word too (charter step
/// 5). The third result is R in region-key order: only identity F64 lanes
/// of this exact birth ShapeId set a bit. A returned id is a guard immediate:
/// it joins the module's seed set like any other.
pub(crate) fn static_region_slots(
    keys_global: &str,
    keys: &[String],
    boxed_mask: u32,
) -> Option<(StaticWord, Vec<u32>, u32)> {
    MODULE_STATIC_IDS.with(|m| {
        let m = m.borrow();
        let (id, shape) = m.get(keys_global)?;
        if !shape.constfn.is_empty() {
            return None;
        }
        let names: Vec<&[u8]> = shape
            .keys
            .strip_suffix(&[0])
            .unwrap_or(&shape.keys)
            .split(|&b| b == 0)
            .collect();
        if names.len() != shape.key_count as usize || shape.live < shape.key_count {
            return None;
        }
        let slots = keys
            .iter()
            .map(|k| {
                let at = names.iter().position(|n| *n == k.as_bytes())?;
                (at < 32).then_some(at as u32)
            })
            .collect::<Option<Vec<u32>>>()?;
        let lane_is_any = |slot: u32| (shape.rep >> (2 * slot)) & 0b11 == 0;
        if slots
            .iter()
            .enumerate()
            .any(|(i, &slot)| boxed_mask & (1 << i) != 0 && !lane_is_any(slot))
        {
            return None;
        }
        let r_mask = slots.iter().enumerate().fold(0u32, |mask, (i, &slot)| {
            if (shape.rep >> (2 * slot)) & 0b11 == 0b01 {
                mask | (1 << i)
            } else {
                mask
            }
        });
        note_guard_id(*id, Some(shape));
        Some((crate::layout_ordinals::static_word(*id), slots, r_mask))
    })
}

/// The static id this module's mint of `keys_global` requests. A literal's
/// key-cache builder already mints its plain layout before the class mint, so
/// it needs a startup seed even when no guard embeds this id. Declared-class
/// prototypes differ from the plain key-cache layout and do not need a seed.
///
/// In an image build every class keys global names a compiler-known birth
/// layout, and the driver assigns every such content a static identity and
/// ordinal (`assign_static_shape_ids` over the same `class_birth`
/// derivation), so the class's shape-word global is a compile-time constant.
/// A missing identity there is a compiler bug, never a reason to store a
/// runtime-minted word in module state: module-state globals are shared by
/// every agent of the image (perry/thread workers never run module init),
/// while a dynamic LayoutWord names a row of the minting agent only. `None`
/// is returned only outside an image build (the births pre-pass, or a
/// codegen compile without a program plan).
pub(crate) fn requested_shape_id_for_keys_global(keys_global: &str) -> Option<u32> {
    let id = MODULE_STATIC_IDS.with(|m| {
        m.borrow()
            .get(keys_global)
            .filter(|(_, shape)| shape.constfn.is_empty())
            .map(|(id, shape)| {
                note_guard_id(*id, Some(shape));
                *id
            })
    });
    if id.is_none() && crate::layout_ordinals::image_plan_active() {
        panic!(
            "class keys global {keys_global} has no static layout identity in the image plan: \
             a compiler-known class layout must carry a static ordinal, and a dynamic \
             LayoutWord must not enter agent-shared module state"
        );
    }
    id
}

/// The class births of one module (the driver's pre-pass). The first
/// `defined_len` entries of `class_keys_init_data` are the module's own
/// classes; the rest are imported stubs.
pub(crate) fn module_births(
    module_prefix: &str,
    class_keys_init_data: &[ClassKeysInit],
    defined_len: usize,
    class_header_image_inits: &HashMap<String, (u32, u64, u32)>,
    class_birth_reps: &HashMap<String, u64>,
    class_ids: &HashMap<String, u32>,
) -> Vec<ModuleBirth> {
    let class_ids = &ClassIdsByKeysName::new(class_ids);
    class_keys_init_data
        .iter()
        .enumerate()
        .filter_map(|(i, entry)| {
            let birth = class_birth(
                module_prefix,
                entry,
                class_header_image_inits,
                class_birth_reps,
                class_ids,
            );
            Some(ModuleBirth {
                keys_global: entry.0.clone(),
                class_id: birth.class_id,
                defined: i < defined_len,
                shape: birth.shape?,
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "static_shape_ids_tests.rs"]
mod tests;

/// The classes [`static_prototype_identity`] answers for, sorted.
pub(crate) fn static_prototype_classes() -> Vec<u32> {
    MODULE_FINAL_IDS.with(|m| m.borrow().prototype_classes())
}

/// A prototype candidate from the program-wide completed content set.
pub(crate) fn static_prototype_identity(cid: u32) -> Option<(u32, BirthShape)> {
    MODULE_FINAL_IDS.with(|m| m.borrow().prototype(cid))
}

/// This module's static prototype contents (`BirthProto::Prototype`), by
/// class id: the declaration holders whose keys the driver fixed.
pub(crate) fn module_static_prototypes() -> Vec<(u32, BirthShape)> {
    let mut out: Vec<(u32, BirthShape)> = MODULE_FINAL_IDS.with(|m| {
        m.borrow()
            .keys()
            .filter_map(|shape| match shape.proto {
                BirthProto::Prototype(cid, _) => Some((cid, shape.clone())),
                _ => None,
            })
            .collect()
    });
    out.sort_by_key(|(cid, _)| *cid);
    out.dedup_by_key(|(cid, _)| *cid);
    out
}

pub(crate) fn static_prototype_layout(cid: u32) -> Option<(StaticWord, BirthShape)> {
    static_prototype_identity(cid)
        .map(|(id, shape)| (crate::layout_ordinals::static_word(id), shape))
}

#[derive(Clone)]
pub(crate) struct CallableState {
    module_content_ids: HashMap<BirthShape, u32>,
    module_keys_class_ids: HashMap<String, u32>,
    module_final_ids: Arc<FinalIds>,
    module_static_ids: HashMap<String, (u32, BirthShape)>,
    module_program_ids: ProgramClassShapeIds,
}
pub(crate) fn callable_state() -> CallableState {
    CallableState {
        module_content_ids: MODULE_CONTENT_IDS.with(|s| s.borrow().clone()),
        module_keys_class_ids: MODULE_KEYS_CLASS_IDS.with(|s| s.borrow().clone()),
        module_final_ids: MODULE_FINAL_IDS.with(|s| s.borrow().clone()),
        module_static_ids: MODULE_STATIC_IDS.with(|s| s.borrow().clone()),
        module_program_ids: MODULE_PROGRAM_IDS.with(|s| s.borrow().clone()),
    }
}
impl CallableState {
    pub(crate) fn install(&self) {
        MODULE_CONTENT_IDS.with(|s| *s.borrow_mut() = self.module_content_ids.clone());
        MODULE_KEYS_CLASS_IDS.with(|s| *s.borrow_mut() = self.module_keys_class_ids.clone());
        MODULE_FINAL_IDS.with(|s| *s.borrow_mut() = self.module_final_ids.clone());
        MODULE_STATIC_IDS.with(|s| *s.borrow_mut() = self.module_static_ids.clone());
        MODULE_PROGRAM_IDS.with(|s| *s.borrow_mut() = self.module_program_ids.clone());
        MODULE_FINAL_USES.with(|s| s.borrow_mut().clear());
        MODULE_SEEDS.with(|s| s.borrow_mut().clear());
    }
}
pub(crate) struct CallableEffects {
    module_final_uses: BTreeMap<u32, BirthShape>,
    module_seeds: BTreeMap<u32, BirthShape>,
}
pub(crate) fn take_callable_effects() -> CallableEffects {
    CallableEffects {
        module_final_uses: MODULE_FINAL_USES.with(|s| std::mem::take(&mut *s.borrow_mut())),
        module_seeds: MODULE_SEEDS.with(|s| std::mem::take(&mut *s.borrow_mut())),
    }
}
impl CallableEffects {
    pub(crate) fn merge(self) {
        MODULE_FINAL_USES.with(|s| s.borrow_mut().extend(self.module_final_uses));
        MODULE_SEEDS.with(|s| s.borrow_mut().extend(self.module_seeds));
    }
}
