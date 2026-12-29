//! Points-to sets. A set of two or more members is shared storage; during a
//! solve the solver interns it in a `SetTable`, so equal sets are one
//! allocation and a set already held by a successor is found by a pointer
//! test. The Fx hasher lives in `perry_hir::fx`.

// Iteration order of the maps and sets that use it is never observable in
// output: every dump sorts.
pub use perry_hir::fx::{FxBuild, FxHashMap, FxHashSet, FxHasher};

use std::cell::Cell;
use std::rc::Rc;

const SMALL_MAX: usize = 48;

/// A set of token ids: none or one member by value, more as shared storage.
#[derive(Clone, Debug)]
pub enum Pts {
    Small(Option<u32>),
    Set(Rc<SetData>),
}

impl Default for Pts {
    fn default() -> Self {
        Pts::Small(None)
    }
}

/// The members of a set of two or more, with an order-free content hash.
#[derive(Debug)]
pub struct SetData {
    hash: u64,
    /// Not 0: held by the solve's `SetTable` (the only interned set with
    /// this content), under this serial id. The table gives a new id on
    /// every entry, so one id names one content for ever: storage that
    /// grows in place leaves the table and enters it again.
    id: Cell<u64>,
    /// Rule GROWN-NAME: not 0: a name of this content (`SetTable::grown`).
    /// Two sets with one name are equal; equal sets may have two names.
    name: Cell<u32>,
    /// Changed by `SetData::insert` alone, which updates `hash` and drops
    /// `name`: a name that outlives its content makes two sets equal.
    items: Items,
}

#[derive(Clone, Debug)]
enum Items {
    Sorted(Vec<u32>),
    Hashed(FxHashSet<u32>),
}

/// A copy is never interned: only the table's own entry is.
impl Clone for SetData {
    fn clone(&self) -> Self {
        SetData {
            hash: self.hash,
            id: Cell::new(0),
            name: Cell::new(0),
            items: self.items.clone(),
        }
    }
}

/// One member's share of the content hash (a sum, so the order of arrival
/// does not matter).
pub(crate) fn mix(t: u32) -> u64 {
    let mut z = (t as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

impl SetData {
    fn from_sorted(v: Vec<u32>) -> Self {
        let hash = v.iter().fold(0u64, |h, &t| h.wrapping_add(mix(t)));
        let items = if v.len() > SMALL_MAX {
            Items::Hashed(v.into_iter().collect())
        } else {
            Items::Sorted(v)
        };
        SetData {
            hash,
            id: Cell::new(0),
            name: Cell::new(0),
            items,
        }
    }

    fn len(&self) -> usize {
        match &self.items {
            Items::Sorted(v) => v.len(),
            Items::Hashed(s) => s.len(),
        }
    }

    fn contains(&self, t: u32) -> bool {
        match &self.items {
            Items::Sorted(v) => v.binary_search(&t).is_ok(),
            Items::Hashed(s) => s.contains(&t),
        }
    }

    fn insert(&mut self, t: u32) -> bool {
        let new = match &mut self.items {
            Items::Sorted(v) => match v.binary_search(&t) {
                Ok(_) => false,
                Err(at) => {
                    v.insert(at, t);
                    true
                }
            },
            Items::Hashed(s) => s.insert(t),
        };
        if new {
            self.hash = self.hash.wrapping_add(mix(t));
            self.name.set(0);
            if let Items::Sorted(v) = &mut self.items {
                if v.len() > SMALL_MAX {
                    self.items = Items::Hashed(std::mem::take(v).into_iter().collect());
                }
            }
        }
        new
    }

    fn all_in(&self, other: &SetData) -> bool {
        match &self.items {
            Items::Sorted(v) => v.iter().all(|&t| other.contains(t)),
            Items::Hashed(s) => s.iter().all(|&t| other.contains(t)),
        }
    }
}

impl Pts {
    pub fn contains_tok(&self, t: u32) -> bool {
        match self {
            Pts::Small(v) => *v == Some(t),
            Pts::Set(s) => s.contains(t),
        }
    }

    /// `self` ⊆ `other`, decided without a scan: a singleton contained in
    /// `other`, or the same interned storage (equal content).
    pub(crate) fn covered_by(&self, other: &Self) -> bool {
        match (self, other) {
            (Pts::Small(a), _) => matches!(*a, Some(t) if other.contains_tok(t)),
            (Pts::Set(a), Pts::Set(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }

    /// The serial id of an interned set (`SetTable`): one id, one content.
    pub(crate) fn set_id(&self) -> Option<u64> {
        match self {
            Pts::Set(s) if s.id.get() != 0 => Some(s.id.get()),
            _ => None,
        }
    }

    /// The address of shared storage (statistics: equal addresses are one
    /// stored set).
    pub(crate) fn storage_id(&self) -> Option<usize> {
        match self {
            Pts::Small(_) => None,
            Pts::Set(s) => Some(Rc::as_ptr(s) as usize),
        }
    }

    /// Stored as a hash set (more than `SMALL_MAX` members).
    pub(crate) fn is_hashed(&self) -> bool {
        matches!(self, Pts::Set(s) if matches!(s.items, Items::Hashed(_)))
    }

    /// Storage-level insert outside a solve (no interning; copies shared
    /// storage first). True when new.
    #[cfg(test)]
    pub(crate) fn insert(&mut self, t: u32) -> bool {
        match self {
            Pts::Small(v) => {
                if *v == Some(t) {
                    return false;
                }
                if let Some(a) = *v {
                    let mut all = vec![a, t];
                    all.sort_unstable();
                    *self = Pts::Set(Rc::new(SetData::from_sorted(all)));
                } else {
                    *v = Some(t);
                }
                true
            }
            Pts::Set(s) => !s.contains(t) && Rc::make_mut(s).insert(t),
        }
    }

    /// A handle on the same storage.
    #[cfg(test)]
    pub(crate) fn shared_clone(&mut self) -> Self {
        self.clone()
    }

    pub(crate) fn len(&self) -> usize {
        match self {
            Pts::Small(v) => v.is_some() as usize,
            Pts::Set(s) => s.len(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Append the members, sorted, to `out` (a reused buffer).
    pub(crate) fn sorted_into(&self, out: &mut Vec<u32>) {
        match self {
            Pts::Small(v) => out.extend(*v),
            Pts::Set(s) => match &s.items {
                Items::Sorted(v) => out.extend_from_slice(v),
                Items::Hashed(h) => {
                    let at = out.len();
                    out.extend(h.iter().copied());
                    sort_u32(&mut out[at..]);
                }
            },
        }
    }

    /// The least member `keep` holds (`None`: it holds none), found without
    /// sorting: the answer a search of the sorted members gives.
    pub(crate) fn min_where(&self, mut keep: impl FnMut(u32) -> bool) -> Option<u32> {
        match self {
            Pts::Small(v) => v.filter(|&t| keep(t)),
            Pts::Set(s) => match &s.items {
                Items::Sorted(v) => v.iter().copied().find(|&t| keep(t)),
                Items::Hashed(h) => {
                    let mut least = None;
                    for &t in h {
                        if least.is_none_or(|b| t < b) && keep(t) {
                            least = Some(t);
                        }
                    }
                    least
                }
            },
        }
    }

    /// Append the members to `out` in storage order (for order-free uses:
    /// a membership test over every member).
    pub(crate) fn members_into(&self, out: &mut Vec<u32>) {
        match self {
            Pts::Small(v) => out.extend(*v),
            Pts::Set(s) => match &s.items {
                Items::Sorted(v) => out.extend_from_slice(v),
                Items::Hashed(h) => out.extend(h.iter().copied()),
            },
        }
    }

    /// Sorted copy of the members.
    pub(crate) fn to_sorted(&self) -> Vec<u32> {
        let mut v = Vec::with_capacity(self.len());
        self.sorted_into(&mut v);
        v
    }
}

thread_local! {
    static RADIX_TMP: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Sorts `v` ascending. A hashed set's members (more than `SMALL_MAX`) take
/// a least-significant-digit radix sort over the 11-bit digits their
/// largest member uses: two passes for any id below 2^22, where a
/// comparison sort costs n log n. Ascending order of u32 values is one
/// order, so the result is exactly the comparison sort's.
pub(crate) fn sort_u32(v: &mut [u32]) {
    const RADIX_MIN: usize = 128;
    const BITS: u32 = 11;
    const MASK: u32 = (1 << BITS) - 1;
    if v.len() < RADIX_MIN {
        v.sort_unstable();
        return;
    }
    fn pass(src: &[u32], dst: &mut [u32], shift: u32) {
        let mut at = [0usize; 1 << BITS];
        for &x in src {
            at[((x >> shift) & MASK) as usize] += 1;
        }
        let mut sum = 0;
        for c in at.iter_mut() {
            let n = *c;
            *c = sum;
            sum += n;
        }
        for &x in src {
            let d = ((x >> shift) & MASK) as usize;
            dst[at[d]] = x;
            at[d] += 1;
        }
    }
    let max = v.iter().copied().max().unwrap_or(0);
    RADIX_TMP.with(|t| {
        let mut tmp = t.borrow_mut();
        tmp.clear();
        tmp.resize(v.len(), 0);
        let mut in_v = true;
        let mut shift = 0;
        while shift < 32 && (shift == 0 || max >> shift != 0) {
            if in_v {
                pass(v, &mut tmp, shift);
            } else {
                pass(&tmp, v, shift);
            }
            in_v = !in_v;
            shift += BITS;
        }
        if !in_v {
            v.copy_from_slice(&tmp);
        }
    });
}

/// One solve's interned sets: content hash -> the one interned set of that
/// content (`more` holds the rare second set of a hash). It holds only sets
/// some node holds now (`release`), is the storage's index and not a cache
/// of results, and is cleared when the solve ends (`clear`).
#[derive(Default)]
pub struct SetTable {
    first: FxHashMap<u64, Rc<SetData>>,
    more: FxHashMap<u64, Vec<Rc<SetData>>>,
    /// Members copied to make a set that no other node held yet.
    pub copies: u64,
    /// The last serial id given (`SetData::id`). It only grows, also across
    /// `clear`, so an id is never given twice.
    last_id: u64,
    /// Rule SUBSET-MEMO: pairs (a, b) of set ids where set a ⊆ set b. An id
    /// names one content, so a pair holds for ever; it is a memo of results
    /// and may be dropped at any time (`SUBSETS_MAX`, `clear`).
    subsets: FxHashSet<(u64, u64)>,
    /// Statistics of the memo: [pairs learnt, hits, times emptied at the
    /// bound, most pairs held].
    pub subset_stats: [u64; 4],
    /// Negative control (`FactsConfig::sabotage` = `submemo-stale`): storage
    /// that grows in place keeps its id, so a learnt pair outlives the
    /// content it was learnt for.
    pub stale_id_sabotage: bool,
    /// The solve without the memo: the same sets for more work (tests
    /// compare the two).
    pub subset_off: bool,
    /// Rule OFFERED: (set id, target node) -> the offer epoch
    /// (`Model::offered_known`) at which every member of that set was last
    /// offered to that node. An id names one content and a node id one node
    /// for the whole solve; a memo of results, dropped at any time
    /// (`Model::offered_learn`'s bound, `clear`).
    /// The id's two halves and the node: 16 bytes a record.
    offered: FxHashMap<[u32; 3], u32>,
    /// Statistics of that memo: [records learnt, hits, times emptied at the
    /// bound, most records held, the hits that were made at a pop].
    pub offered_stats: [u64; 5],
    /// Rule GROWN-NAME (cost only): (name of a set, token) -> name of the set
    /// with that token added. Nodes that receive the same tokens one at a
    /// time pass through the same contents, and each step of each node finds
    /// the equal interned set: the name answers in place of a scan of all
    /// members. A memo of results, dropped at any time (`GROWN_MAX`,
    /// `clear`).
    grown: FxHashMap<(u32, u32), u32>,
    /// The last name given (`SetData::name`); none is given twice.
    last_name: u32,
    /// The solve without rule GROWN-NAME (tests compare the two).
    #[cfg(test)]
    pub grown_off: bool,
    /// Members compared to find an equal set of more than `SMALL_MAX`.
    #[cfg(test)]
    pub scanned: Cell<u64>,
    /// The solve without rule OFFERED (`PERRY_FACTS_OFFERED=0`; tests
    /// compare the two).
    pub offered_off: bool,
}

/// The key of a record of rule OFFERED (`SetTable::offered`).
fn offered_key(a: u64, d: u32) -> [u32; 3] {
    [a as u32, (a >> 32) as u32, d]
}

/// The memo of subset pairs is emptied when it holds this many (16 bytes a
/// pair: at most ~36 MB with the table's slack). A miss only costs the
/// delivery it would have saved.
const SUBSETS_MAX: usize = 1 << 20;

/// The memo of rule GROWN-NAME is emptied when it holds this many (13 bytes
/// a slot: under 32 MB with the table's slack).
const GROWN_MAX: usize = 7 << 18;

impl SetTable {
    fn find(&self, hash: u64, len: usize, eq: impl Fn(&SetData) -> bool) -> Option<Rc<SetData>> {
        let hit = |s: &&Rc<SetData>| s.len() == len && eq(s);
        if let Some(s) = self.first.get(&hash).filter(hit) {
            return Some(s.clone());
        }
        self.more.get(&hash)?.iter().find(hit).cloned()
    }

    /// `o` holds every member of `s` and `new`, whose union is named `name`
    /// (0: no name). Rule GROWN-NAME: an equal name answers without a scan.
    fn holds_all(&self, o: &SetData, s: &SetData, new: &[u32], name: u32) -> bool {
        let named = name != 0 && o.name.get() == name;
        if named && !cfg!(any(test, debug_assertions)) {
            return true;
        }
        #[cfg(test)]
        if !named && s.len() > SMALL_MAX {
            self.scanned.set(self.scanned.get() + s.len() as u64);
        }
        let held = new.iter().all(|&t| o.contains(t)) && s.all_in(o);
        assert!(held || !named, "GROWN-NAME: two contents have name {name}");
        held
    }

    fn insert(&mut self, s: &Rc<SetData>) {
        self.last_id += 1;
        s.id.set(self.last_id);
        match self.first.entry(s.hash) {
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(s.clone());
            }
            std::collections::hash_map::Entry::Occupied(_) => {
                self.more.entry(s.hash).or_default().push(s.clone());
            }
        }
    }

    fn remove(&mut self, s: &Rc<SetData>) {
        s.id.set(0);
        let h = s.hash;
        if self.first.get(&h).is_some_and(|f| Rc::ptr_eq(f, s)) {
            match self.more.get_mut(&h).and_then(|v| v.pop()) {
                Some(next) => {
                    self.first.insert(h, next);
                }
                None => {
                    self.first.remove(&h);
                }
            }
        } else if let Some(v) = self.more.get_mut(&h) {
            v.retain(|o| !Rc::ptr_eq(o, s));
        }
        if self.more.get(&h).is_some_and(|v| v.is_empty()) {
            self.more.remove(&h);
        }
    }

    /// The interned set equal to `p` (taking it frees `p`'s storage), or
    /// `p` itself, interned.
    pub(crate) fn intern(&mut self, p: Pts) -> Pts {
        let Pts::Set(s) = p else { return p };
        if s.id.get() != 0 {
            return Pts::Set(s);
        }
        let eq = |o: &SetData| self.holds_all(o, &s, &[], s.name.get());
        if let Some(found) = self.find(s.hash, s.len(), eq) {
            return Pts::Set(found);
        }
        self.insert(&s);
        Pts::Set(s)
    }

    /// A node no longer holds `p`: a set only the table still holds leaves
    /// it (and its storage is freed).
    pub(crate) fn release(&mut self, p: Pts) {
        if let Pts::Set(s) = &p {
            if s.id.get() != 0 && Rc::strong_count(s) == 2 {
                self.remove(s);
            }
        }
    }

    /// Rule GROWN-NAME: the name of interned set `s` with `new` added, and
    /// the key it is recorded under. `None` when the rule does not apply:
    /// a scan of a small set costs no more than the memo.
    fn grown_name(&mut self, s: &SetData, new: &[u32]) -> Option<((u32, u32), u32)> {
        #[cfg(test)]
        if self.grown_off {
            return None;
        }
        let &[t] = new else { return None };
        // Two names a call at most.
        if s.id.get() == 0 || s.len() <= SMALL_MAX || self.last_name >= u32::MAX - 2 {
            return None;
        }
        if s.name.get() == 0 {
            self.last_name += 1;
            s.name.set(self.last_name);
        }
        if self.grown.len() >= GROWN_MAX {
            self.grown = Default::default();
        }
        let key = (s.name.get(), t);
        let name = *self.grown.entry(key).or_insert_with(|| {
            self.last_name += 1;
            self.last_name
        });
        Some((key, name))
    }

    /// Rule GROWN-NAME: `p` is the interned set that `grown_name` answered
    /// `grown` for. A set found by a scan has a name of its own: from now on
    /// the memo answers that one, so the next step is found by name.
    fn grown_learn(&mut self, grown: Option<((u32, u32), u32)>, p: &SetData) {
        let Some((key, name)) = grown else { return };
        match p.name.get() {
            0 => p.name.set(name),
            had if had != name => {
                self.grown.insert(key, had);
            }
            _ => {}
        }
    }

    /// `old` ∪ `new`, interned, where `new` holds distinct members not in
    /// `old`. Storage this node holds alone grows in place; a shared set is
    /// never changed: the equal interned set is taken when there is one,
    /// else the set is copied once.
    pub(crate) fn extend(&mut self, old: Pts, new: &[u32]) -> Pts {
        if new.is_empty() {
            return old;
        }
        let len = old.len() + new.len();
        let hash = new.iter().fold(0u64, |h, &t| h.wrapping_add(mix(t)));
        match old {
            Pts::Small(v) => {
                if len == 1 {
                    return Pts::Small(Some(new[0]));
                }
                let hash = v.iter().fold(hash, |h, &t| h.wrapping_add(mix(t)));
                let eq = |o: &SetData| v.iter().chain(new).all(|&t| o.contains(t));
                if let Some(found) = self.find(hash, len, eq) {
                    return Pts::Set(found);
                }
                let mut all: Vec<u32> = v.into_iter().collect();
                all.extend_from_slice(new);
                all.sort_unstable();
                let s = Rc::new(SetData::from_sorted(all));
                self.insert(&s);
                Pts::Set(s)
            }
            Pts::Set(mut s) => {
                let held = s.id.get();
                let grown_name = self.grown_name(&s, new);
                if Rc::strong_count(&s) == 1 + (held != 0) as usize {
                    if held != 0 {
                        self.remove(&s);
                    }
                    let data = Rc::get_mut(&mut s).expect("storage held by this node alone");
                    for &t in new {
                        data.insert(t);
                    }
                    if let Some((_, name)) = grown_name {
                        data.name.set(name);
                    }
                    // The grown content enters the table under a new id.
                    let grown = Rc::as_ptr(&s);
                    let p = self.intern(Pts::Set(s));
                    if self.stale_id_sabotage && held != 0 {
                        if let Pts::Set(r) = &p {
                            if Rc::as_ptr(r) == grown {
                                r.id.set(held);
                            }
                        }
                    }
                    if let Pts::Set(r) = &p {
                        self.grown_learn(grown_name, r);
                    }
                    return p;
                }
                let hash = s.hash.wrapping_add(hash);
                let name = grown_name.map_or(0, |(_, name)| name);
                let eq = |o: &SetData| self.holds_all(o, &s, new, name);
                let next = match self.find(hash, len, eq) {
                    Some(found) => found,
                    None => {
                        self.copies += s.len() as u64;
                        let mut data = (*s).clone();
                        for &t in new {
                            data.insert(t);
                        }
                        let made = Rc::new(data);
                        self.insert(&made);
                        made
                    }
                };
                self.grown_learn(grown_name, &next);
                self.release(Pts::Set(s));
                Pts::Set(next)
            }
        }
    }

    /// The members of `old` that `keep` holds, interned: `old` itself when
    /// it holds no other. A set is never changed in place: the filtered set
    /// is built, and the equal interned set taken when there is one.
    pub(crate) fn retain(&mut self, old: Pts, keep: impl Fn(u32) -> bool) -> Pts {
        let mut v = Vec::with_capacity(old.len());
        old.sorted_into(&mut v);
        let len = v.len();
        v.retain(|&t| keep(t));
        if v.len() == len {
            return old;
        }
        self.release(old);
        if v.len() <= 1 {
            return Pts::Small(v.first().copied());
        }
        let hash = v.iter().fold(0u64, |h, &t| h.wrapping_add(mix(t)));
        if let Some(found) = self.find(hash, v.len(), |o| v.iter().all(|&t| o.contains(t))) {
            return Pts::Set(found);
        }
        let s = Rc::new(SetData::from_sorted(v));
        self.insert(&s);
        Pts::Set(s)
    }

    /// The solve ended: the sets stay with their nodes, the index goes (and
    /// the memo of subset pairs with it).
    pub(crate) fn clear(&mut self) {
        for s in self.first.values().chain(self.more.values().flatten()) {
            s.id.set(0);
        }
        self.first = Default::default();
        self.more = Default::default();
        self.subsets = Default::default();
        self.offered = Default::default();
        self.grown = Default::default();
    }

    /// Rule OFFERED: the epoch at which the set with id `a` was last offered
    /// whole to node `d`, if that is recorded.
    pub(crate) fn offered_at(&self, a: u64, d: u32) -> Option<u32> {
        self.offered.get(&offered_key(a, d)).copied()
    }

    /// Rule OFFERED: every member of the set with id `a` was offered to node
    /// `d` at `epoch`. At `bound` records the memo is emptied and its
    /// storage freed: a miss only costs the delivery it would have saved.
    pub(crate) fn offered_learn(&mut self, a: u64, d: u32, epoch: u32, bound: usize) {
        let key = offered_key(a, d);
        if self.offered.len() >= bound && !self.offered.contains_key(&key) {
            self.offered = Default::default();
            self.offered_stats[2] += 1;
        }
        if self.offered.insert(key, epoch).is_none() {
            self.offered_stats[0] += 1;
            self.offered_stats[3] = self.offered_stats[3].max(self.offered.len() as u64);
        }
    }

    /// Rule OFFERED: no record is left.
    pub(crate) fn offered_clear(&mut self) {
        self.offered = Default::default();
    }

    /// Rule SUBSET-MEMO: is "set `a` ⊆ set `b`" a learnt pair? `None` when
    /// one of them is no interned set of two or more (no probe was made).
    pub(crate) fn subset_known(&mut self, a: &Pts, b: &Pts) -> Option<bool> {
        if self.subset_off {
            return None;
        }
        let (a, b) = (a.set_id()?, b.set_id()?);
        let hit = self.subsets.contains(&(a, b));
        self.subset_stats[1] += hit as u64;
        Some(hit)
    }

    /// Rule SUBSET-MEMO: the set that had id `a` is a subset of `b` (the
    /// caller's edge delivered every member of it into `b`, over one or more
    /// deliveries, and none was left out: `Model::subset_learn`).
    pub(crate) fn subset_learn(&mut self, a: u64, b: &Pts) {
        let Some(b) = b.set_id() else { return };
        if a == b {
            return;
        }
        if self.subsets.len() >= SUBSETS_MAX {
            self.subsets.clear();
            self.subset_stats[2] += 1;
        }
        if self.subsets.insert((a, b)) {
            self.subset_stats[0] += 1;
            self.subset_stats[3] = self.subset_stats[3].max(self.subsets.len() as u64);
        }
    }
}

/// A rule's "done" set whose every probe is solve work (BOUND1 R-WORK, I4): a
/// duplicate probe costs a hash lookup, so it is counted like a delivery. The
/// count is read by `Model::work_total`; the members are the plain set.
#[derive(Debug)]
pub struct ProbeSet<T> {
    set: FxHashSet<T>,
    probes: Cell<u64>,
}

impl<T> Default for ProbeSet<T> {
    fn default() -> Self {
        ProbeSet {
            set: FxHashSet::default(),
            probes: Cell::new(0),
        }
    }
}

impl<T: std::hash::Hash + Eq> ProbeSet<T> {
    /// `FxHashSet::insert`, one probe.
    pub fn insert(&mut self, k: T) -> bool {
        self.probes.set(self.probes.get() + 1);
        self.set.insert(k)
    }
    /// `FxHashSet::contains`, one probe.
    pub fn contains(&self, k: &T) -> bool {
        self.probes.set(self.probes.get() + 1);
        self.set.contains(k)
    }
    /// Probes made so far.
    pub fn probes(&self) -> u64 {
        self.probes.get()
    }
}

impl<T> std::ops::Deref for ProbeSet<T> {
    type Target = FxHashSet<T>;
    fn deref(&self) -> &FxHashSet<T> {
        &self.set
    }
}

impl<'a, T> IntoIterator for &'a ProbeSet<T> {
    type Item = &'a T;
    type IntoIter = std::collections::hash_set::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.set.iter()
    }
}
