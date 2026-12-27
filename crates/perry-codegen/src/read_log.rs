//! What a module's lowering asked the whole-program stores.
//!
//! Six stores hold facts of the whole program: the layout plan
//! ([`crate::layout_ordinals`]), the prototype census and the shadow writes
//! ([`crate::proto_constants`]), the class layouts ([`crate::ProgramLayouts`]),
//! the program facts ([`crate::ProgramFactsView`]) and what names of
//! other modules stand for ([`crate::TypeAliases`], [`crate::ImportedEnums`]). A module reads a few answers of each. The
//! functions that answer it note every question with a hash of the answer in
//! the module's [`ReadLog`], so a cached object can be reused exactly when the
//! stores of this build still give those answers ([`changed_read`]): lowering
//! is a function of the module's own inputs and of what it was told.
//!
//! A question that names a site of the module names it by its place in the
//! module ([`Places`]), as the module's identity does.
//!
//! The log belongs to the module job, not to a thread: the job [`enter`]s it
//! and `codegen::callable_workers` hands it to the threads that lower the
//! module's callables. Where no log is entered (a births pre-pass whose result is
//! not kept, the seed unit, the driver) nothing is noted.

use std::borrow::Borrow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use perry_hir::folded_call::Site;
pub(crate) use perry_hir::stable_hash::Places;
use serde::{Deserialize, Serialize};

/// One question to a store. Arguments that are large contents are hashes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Query {
    /// The layout plan: is there one, and is it a dynamic-layout image's.
    PlanMode,
    /// The class family block of the plan's row space.
    FamilyBlock,
    /// The plan as a whole (the entry module's image header).
    WholePlan,
    /// The layout word of a shape identity: its number, or in a build with
    /// word cells the name of its cell. So for every question for a word.
    IdentityWord(u32),
    /// The layout word of a descriptor, by the hash of its full key.
    DescriptorWord(u64),
    DescriptorTemplate(String),
    /// The rows a class family's instances can carry, by descriptor symbol.
    FamilyRows(String),
    EmptyOrdinary,
    /// The identity and word of a birth content, by its hash.
    ContentWord(u64),
    /// The number in a word cell, where a build with word cells uses it.
    CellNumber(String),
    /// The order of the numbers in some word cells.
    CellOrder(Vec<String>),
    ClassDeclImaged(u32),
    ClassRow(u32),
    MethodConstant(String),
    CreateAddFree(String),
    PrototypeName(String),
    ShadowTests,
    ShadowNames,
    ChainBlocker {
        receiver: Option<u32>,
        chain: Vec<u32>,
        method: String,
    },
    /// A row of one of the class layout tables.
    Row(u8, RowKey),
    /// Whether that table has the row.
    Holds(u8, RowKey),
    AllRows(u8),
    /// Whether that table has any row.
    Empty(u8),
    /// A fact that is one value ([`Fact`]).
    Value(u8),
    /// The families whose parent chain reaches a class.
    Descending(u32),
    /// The one literal family of the objects with these property keys, or
    /// created from these classes.
    LiteralFamily {
        keys: BTreeSet<String>,
        classes: BTreeSet<u32>,
    },
    /// The classes the program facts give an I32 lane at a key.
    RestLanes(String),
    /// Whether the program's reach leaves a body of the module out.
    InactiveBody(u32, String),
    /// The place of a position that an answer named.
    PlaceOf(u32),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RowKey {
    Id(u32),
    Name(String),
    /// An enum and its member.
    Names((String, String)),
    /// A source offset or class id, and a member name.
    Member((u32, String)),
    Pair((u32, u32)),
    Nested((u32, u8, u8)),
    MethodSite((Site, String)),
    Accessor((u32, String, crate::AccessorKind)),
    /// A key with a position at which the module has no node: the key as it
    /// is, and the positions of the whole module ([`Places::unmoved`]).
    Unplaced(Box<RowKey>, u64),
}

impl RowKey {
    /// The key of a table of sites with each position replaced; `None`: `to`
    /// has none for one of them.
    fn moved(&self, mut to: impl FnMut(u32) -> Option<u32>) -> Option<Self> {
        Some(match self {
            Self::Id(at) => Self::Id(to(*at)?),
            Self::Name(name) => Self::Name(name.clone()),
            Self::Names(names) => Self::Names(names.clone()),
            Self::Member((at, name)) => Self::Member((to(*at)?, name.clone())),
            Self::Pair((start, end)) => Self::Pair((to(*start)?, to(*end)?)),
            Self::Nested((at, op, nest)) => Self::Nested((to(*at)?, *op, *nest)),
            Self::MethodSite((site, name)) => {
                let site = match site {
                    Site::Callee(at) => Site::Callee(to(*at)?),
                    Site::Recv(at) => Site::Recv(to(*at)?),
                    Site::Local(id) => Site::Local(*id),
                };
                Self::MethodSite((site, name.clone()))
            }
            Self::Accessor((at, name, kind)) => Self::Accessor((to(*at)?, name.clone(), *kind)),
            Self::Unplaced(..) => return None,
        })
    }

    /// The key as the log names it: by the places of its positions.
    fn placed(self, places: &Places) -> Self {
        match self.moved(|at| places.of(at)) {
            Some(key) => key,
            None => Self::Unplaced(Box::new(self), places.unmoved()),
        }
    }

    /// The key that a module with these places asks for under this name.
    fn positioned(&self, places: &Places) -> Option<Self> {
        match self {
            Self::Unplaced(key, unmoved) => (places.unmoved() == *unmoved).then(|| (**key).clone()),
            key => key.moved(|place| places.at(place)),
        }
    }
}

pub trait AsRowKey {
    fn row_key(&self) -> RowKey;
}
impl AsRowKey for u32 {
    fn row_key(&self) -> RowKey {
        RowKey::Id(*self)
    }
}
impl AsRowKey for str {
    fn row_key(&self) -> RowKey {
        RowKey::Name(self.to_string())
    }
}
impl AsRowKey for String {
    fn row_key(&self) -> RowKey {
        self.as_str().row_key()
    }
}

/// A key a table owns, found in a noted question.
pub trait StoredKey: Ord + Hash + AsRowKey {
    fn in_row(row: &RowKey) -> Option<&Self>;
}
macro_rules! stored_keys {
    ($($key:ty => $row:ident),* $(,)?) => { $(
        impl StoredKey for $key {
            fn in_row(row: &RowKey) -> Option<&Self> {
                match row {
                    RowKey::$row(key) => Some(key),
                    _ => None,
                }
            }
        }
    )* };
}
macro_rules! composite_keys {
    ($($key:ty => $row:ident),* $(,)?) => {
        $( impl AsRowKey for $key {
            fn row_key(&self) -> RowKey {
                RowKey::$row(self.clone())
            }
        } )*
        stored_keys!($($key => $row),*);
    };
}
stored_keys!(u32 => Id, String => Name);
composite_keys!(
    (String, String) => Names,
    (u32, String) => Member,
    (u32, u32) => Pair,
    (u32, u8, u8) => Nested,
    (Site, String) => MethodSite,
    (u32, String, crate::AccessorKind) => Accessor,
);

/// The same value hashes alike in every process of one compiler build, and
/// the object key names the build.
pub(crate) fn hash_of(value: &(impl Hash + ?Sized)) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// The hash under which `answer` is noted.
pub fn answer_hash(answer: &(impl Hash + ?Sized)) -> u64 {
    hash_of(answer)
}

/// The questions of one module job and the hashes of their answers.
#[derive(Clone, Default)]
pub struct ReadLog {
    reads: Arc<Mutex<HashMap<Query, u64>>>,
    places: Arc<Places>,
}

impl ReadLog {
    /// The log of the module with these places.
    pub fn new(places: Arc<Places>) -> Self {
        Self {
            reads: Arc::default(),
            places,
        }
    }
    /// The log in one order, whichever thread asked first.
    pub fn reads(&self) -> Vec<(Query, u64)> {
        let reads = self.reads.lock().unwrap_or_else(|e| e.into_inner());
        let mut reads: Vec<_> = reads.iter().map(|(q, a)| (q.clone(), *a)).collect();
        reads.sort();
        reads
    }
}

thread_local! {
    static CURRENT: RefCell<Option<ReadLog>> = const { RefCell::new(None) };
}

/// Restores the thread's previous log when dropped.
pub struct LogScope(Option<ReadLog>, std::marker::PhantomData<*const ()>);

impl Drop for LogScope {
    fn drop(&mut self) {
        let previous = self.0.take();
        CURRENT.with(|current| *current.borrow_mut() = previous);
    }
}

/// Note this thread's questions in `log` until the scope ends.
pub fn enter(log: Option<ReadLog>) -> LogScope {
    LogScope(
        CURRENT.with(|current| current.replace(log)),
        std::marker::PhantomData,
    )
}

pub(crate) fn current() -> Option<ReadLog> {
    CURRENT.with(|current| current.borrow().clone())
}

/// Note a question and its answer. A store does not change while a module is
/// lowered, so a question that is already in the log keeps its answer.
pub(crate) fn note(query: impl FnOnce() -> Query, answer: impl FnOnce() -> u64) {
    note_placed(|_| query(), |_| answer())
}

/// [`note`], for a question or an answer that names sites of the module.
fn note_placed(query: impl FnOnce(&Places) -> Query, answer: impl FnOnce(&Places) -> u64) {
    CURRENT.with(|current| {
        if let Some(log) = &*current.borrow() {
            let mut reads = log.reads.lock().unwrap_or_else(|e| e.into_inner());
            reads
                .entry(query(&log.places))
                .or_insert_with(|| answer(&log.places));
        }
    })
}

/// Note which site of the module, if any, a position in an answer is.
pub(crate) fn note_position(at: u32) {
    note_placed(|_| Query::PlaceOf(at), |places| place_hash(at, places))
}

/// Which site of the module a position is; where it is none, nothing says
/// where it stands after an edit, so the answer holds while no node moved.
fn place_hash(at: u32, places: &Places) -> u64 {
    hash_of(&places.of(at).ok_or_else(|| places.unmoved()))
}

/// The first noted question that the stores of this build answer differently.
/// `None`: the module, whose places these are, would be told exactly what it
/// was told then.
pub fn changed_read<'a>(
    reads: &'a [(Query, u64)],
    opts: &crate::CompileOptions,
    places: &Places,
) -> Option<&'a Query> {
    // Asking again is not a read of the module.
    let _unlogged = enter(None);
    let plan = crate::layout_ordinals::PlanIndex::of(&opts.program_layout_ordinals);
    reads
        .iter()
        .find(|(query, answer)| {
            if let Query::PlaceOf(at) = query {
                return place_hash(*at, places) != *answer;
            }
            let now = plan
                .answer(query)
                .or_else(|| crate::proto_constants::answer(query))
                .or_else(|| opts.program_layouts.answer(query, places))
                .or_else(|| opts.program_facts.answer(query, places))
                .or_else(|| opts.type_aliases.answer_noted(query, places))
                .or_else(|| opts.imported_enums.answer_noted(query, places))
                .or_else(|| opts.performance_now_is_clock.answer_noted(query, places))
                .or_else(|| opts.process_stdio_unlinked.answer_noted(query, places));
            now != Some(*answer)
        })
        .map(|(query, _)| query)
}

/// A table of a whole-program store. Its rows are private: every access that
/// tells the reader something about them notes it. `TABLE` names the table in
/// the log. `SITES`: the numbers in its keys are source positions of the
/// module ([`SiteTable`]), which the log names by their places.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Table<K, V, const TABLE: u8, const SITES: bool = false> {
    rows: BTreeMap<K, V>,
}

impl<K, V, const TABLE: u8, const SITES: bool> Table<K, V, TABLE, SITES> {
    pub const fn new() -> Self {
        Self {
            rows: BTreeMap::new(),
        }
    }
}

impl<K, V, const TABLE: u8, const SITES: bool> Default for Table<K, V, TABLE, SITES> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: std::fmt::Debug, V: std::fmt::Debug, const TABLE: u8, const SITES: bool> std::fmt::Debug
    for Table<K, V, TABLE, SITES>
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.rows.fmt(f)
    }
}

impl<K, V, const TABLE: u8, const SITES: bool> From<BTreeMap<K, V>> for Table<K, V, TABLE, SITES> {
    fn from(rows: BTreeMap<K, V>) -> Self {
        Self { rows }
    }
}

impl<K: Ord, V, const N: usize, const TABLE: u8, const SITES: bool> From<[(K, V); N]>
    for Table<K, V, TABLE, SITES>
{
    fn from(rows: [(K, V); N]) -> Self {
        rows.into_iter().collect()
    }
}

impl<K: Ord, V, const TABLE: u8, const SITES: bool> FromIterator<(K, V)>
    for Table<K, V, TABLE, SITES>
{
    fn from_iter<I: IntoIterator<Item = (K, V)>>(rows: I) -> Self {
        Self {
            rows: rows.into_iter().collect(),
        }
    }
}

/// Building the store.
impl<K: Ord, V, const TABLE: u8, const SITES: bool> Table<K, V, TABLE, SITES> {
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        self.rows.insert(key, value)
    }
    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.rows.get_mut(key)
    }
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&K, &mut V)> {
        self.rows.iter_mut()
    }
    pub fn clear(&mut self) {
        self.rows.clear()
    }
    /// The rows of a store under construction.
    pub fn rows_mut(&mut self) -> &mut BTreeMap<K, V> {
        &mut self.rows
    }
}

impl<K: Ord, V, const TABLE: u8, const SITES: bool> Extend<(K, V)> for Table<K, V, TABLE, SITES> {
    fn extend<I: IntoIterator<Item = (K, V)>>(&mut self, rows: I) {
        self.rows.extend(rows)
    }
}

impl<K: StoredKey, V: Hash, const TABLE: u8, const SITES: bool> Table<K, V, TABLE, SITES> {
    /// [`Table::answer`], for a table asked by the keys it owns, to a module
    /// with these places.
    pub(crate) fn answer_noted(&self, query: &Query, places: &Places) -> Option<u64> {
        if !SITES {
            return self.answer(query, K::in_row);
        }
        match query {
            Query::Row(table, key) if *table == TABLE => {
                let key = key.positioned(places)?;
                Some(hash_of(&self.rows.get(K::in_row(&key)?)))
            }
            Query::Holds(table, key) if *table == TABLE => {
                let key = key.positioned(places)?;
                Some(hash_of(&self.rows.contains_key(K::in_row(&key)?)))
            }
            Query::AllRows(table) if *table == TABLE => Some(self.hash_rows(places)),
            _ => self.answer(query, K::in_row),
        }
    }
}

impl<K: Ord + Hash + AsRowKey, V: Hash, const TABLE: u8, const SITES: bool>
    Table<K, V, TABLE, SITES>
{
    pub fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Ord + AsRowKey + ?Sized,
    {
        let row = self.rows.get(key);
        note_placed(
            |places| Query::Row(TABLE, Self::name(key.row_key(), places)),
            |_| hash_of(&row),
        );
        row
    }

    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Ord + AsRowKey + ?Sized,
    {
        let held = self.rows.contains_key(key);
        note_placed(
            |places| Query::Holds(TABLE, Self::name(key.row_key(), places)),
            |_| hash_of(&held),
        );
        held
    }

    /// How the log names a key.
    fn name(key: RowKey, places: &Places) -> RowKey {
        if SITES {
            key.placed(places)
        } else {
            key
        }
    }

    /// All rows in their order, each under the name of its key.
    fn hash_rows(&self, places: &Places) -> u64 {
        if !SITES {
            return hash_of(&self.rows);
        }
        let mut hasher = std::hash::DefaultHasher::new();
        self.rows.len().hash(&mut hasher);
        for (key, value) in &self.rows {
            (key.row_key().placed(places), value).hash(&mut hasher);
        }
        hasher.finish()
    }

    fn all(&self) -> &BTreeMap<K, V> {
        note_placed(|_| Query::AllRows(TABLE), |places| self.hash_rows(places));
        &self.rows
    }
    pub fn iter(&self) -> std::collections::btree_map::Iter<'_, K, V> {
        self.all().iter()
    }
    pub fn keys(&self) -> std::collections::btree_map::Keys<'_, K, V> {
        self.all().keys()
    }
    pub fn values(&self) -> std::collections::btree_map::Values<'_, K, V> {
        self.all().values()
    }
    pub fn len(&self) -> usize {
        self.all().len()
    }
    pub fn is_empty(&self) -> bool {
        let empty = self.rows.is_empty();
        note(|| Query::Empty(TABLE), || hash_of(&empty));
        empty
    }

    /// The rows for an answer that its store notes itself.
    pub(crate) fn unnoted(&self) -> &BTreeMap<K, V> {
        &self.rows
    }

    /// This table's answer to a noted question; `None`: not a question to it.
    pub(crate) fn answer<Q>(
        &self,
        query: &Query,
        key: impl Fn(&RowKey) -> Option<&Q>,
    ) -> Option<u64>
    where
        K: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        match query {
            Query::Row(table, row) if *table == TABLE => Some(hash_of(&self.rows.get(key(row)?))),
            Query::Holds(table, row) if *table == TABLE => {
                Some(hash_of(&self.rows.contains_key(key(row)?)))
            }
            Query::AllRows(table) if *table == TABLE => Some(hash_of(&self.rows)),
            Query::Empty(table) if *table == TABLE => Some(hash_of(&self.rows.is_empty())),
            _ => None,
        }
    }
}

impl<K, V, Q, const TABLE: u8, const SITES: bool> std::ops::Index<&Q> for Table<K, V, TABLE, SITES>
where
    K: Ord + Hash + AsRowKey + Borrow<Q>,
    V: Hash,
    Q: Ord + AsRowKey + ?Sized,
{
    type Output = V;
    fn index(&self, key: &Q) -> &V {
        self.get(key).expect("a row of the class layout table")
    }
}

impl<'a, K: Ord + Hash + AsRowKey, V: Hash, const TABLE: u8, const SITES: bool> IntoIterator
    for &'a Table<K, V, TABLE, SITES>
{
    type Item = (&'a K, &'a V);
    type IntoIter = std::collections::btree_map::Iter<'a, K, V>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// A [`Table`] of keys without values.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct KeySet<K, const TABLE: u8, const SITES: bool = false> {
    table: Table<K, (), TABLE, SITES>,
    /// Keys the module's own lowering added: no answer of the store.
    own: BTreeSet<K>,
}

/// A [`KeySet`] of class ids or bindings.
pub type IdSet<const TABLE: u8> = KeySet<u32, TABLE>;

/// A [`Table`] whose rows are for sites of the module, by source position.
pub type SiteTable<K, V, const TABLE: u8> = Table<K, V, TABLE, true>;

/// A [`KeySet`] of sites of the module, by source position.
pub type SiteSet<K, const TABLE: u8> = KeySet<K, TABLE, true>;

impl<K, const TABLE: u8, const SITES: bool> Default for KeySet<K, TABLE, SITES> {
    fn default() -> Self {
        Self {
            table: Table::new(),
            own: BTreeSet::new(),
        }
    }
}

impl<K: std::fmt::Debug, const TABLE: u8, const SITES: bool> std::fmt::Debug
    for KeySet<K, TABLE, SITES>
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set()
            .entries(self.table.rows.keys())
            .entries(&self.own)
            .finish()
    }
}

impl<K: Ord, const TABLE: u8, const SITES: bool> FromIterator<K> for KeySet<K, TABLE, SITES> {
    fn from_iter<I: IntoIterator<Item = K>>(keys: I) -> Self {
        Self {
            table: keys.into_iter().map(|key| (key, ())).collect(),
            own: BTreeSet::new(),
        }
    }
}

impl<K: Ord, const TABLE: u8, const SITES: bool> From<BTreeSet<K>> for KeySet<K, TABLE, SITES> {
    fn from(keys: BTreeSet<K>) -> Self {
        keys.into_iter().collect()
    }
}

impl<K: Ord, const N: usize, const TABLE: u8, const SITES: bool> From<[K; N]>
    for KeySet<K, TABLE, SITES>
{
    fn from(keys: [K; N]) -> Self {
        keys.into_iter().collect()
    }
}

/// Building the store.
impl<K: Ord, const TABLE: u8, const SITES: bool> KeySet<K, TABLE, SITES> {
    pub fn insert(&mut self, key: K) -> bool {
        self.table.insert(key, ()).is_none()
    }
    pub fn remove(&mut self, key: &K) -> bool {
        self.table.rows.remove(key).is_some()
    }
    pub fn retain(&mut self, mut keep: impl FnMut(&K) -> bool) {
        self.table.rows.retain(|key, _| keep(key))
    }
    pub fn clear(&mut self) {
        self.table.clear()
    }
}

impl<K: Ord, const TABLE: u8, const SITES: bool> Extend<K> for KeySet<K, TABLE, SITES> {
    fn extend<I: IntoIterator<Item = K>>(&mut self, keys: I) {
        self.table.extend(keys.into_iter().map(|key| (key, ())))
    }
}

impl<K: Ord + Hash + AsRowKey, const TABLE: u8, const SITES: bool> KeySet<K, TABLE, SITES> {
    /// Keys the module's lowering derived from what it was told.
    pub(crate) fn add_own(&mut self, keys: impl IntoIterator<Item = K>) {
        self.own.extend(keys)
    }
    pub fn contains<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Ord + AsRowKey + ?Sized,
    {
        self.own.contains(key) || self.table.contains_key(key)
    }
    /// Whether the store has the key, for an answer that it notes itself.
    pub(crate) fn unnoted_contains(&self, key: &K) -> bool {
        self.table.unnoted().contains_key(key)
    }
    pub fn iter(&self) -> impl Iterator<Item = &K> {
        self.table.all().keys().chain(&self.own)
    }
    pub fn len(&self) -> usize {
        self.iter().count()
    }
    pub fn is_empty(&self) -> bool {
        self.own.is_empty() && self.table.is_empty()
    }
}

impl<K: StoredKey, const TABLE: u8, const SITES: bool> KeySet<K, TABLE, SITES> {
    pub(crate) fn answer_noted(&self, query: &Query, places: &Places) -> Option<u64> {
        self.table.answer_noted(query, places)
    }
}

/// A set of ids a reader can only ask about one id.
pub trait AskedIds {
    fn contains(&self, id: &u32) -> bool;
}
impl AskedIds for BTreeSet<u32> {
    fn contains(&self, id: &u32) -> bool {
        BTreeSet::contains(self, id)
    }
}
impl<const TABLE: u8, const SITES: bool> AskedIds for KeySet<u32, TABLE, SITES> {
    fn contains(&self, id: &u32) -> bool {
        KeySet::contains(self, id)
    }
}

/// A whole-program fact that is one value. `TABLE` names it in the log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Fact<T, const TABLE: u8>(T);

impl<T, const TABLE: u8> From<T> for Fact<T, TABLE> {
    fn from(value: T) -> Self {
        Self(value)
    }
}

impl<T: Copy + Hash, const TABLE: u8> Fact<T, TABLE> {
    pub fn get(&self) -> T {
        note(|| Query::Value(TABLE), || hash_of(&self.0));
        self.0
    }
    pub(crate) fn answer_noted(&self, query: &Query, _places: &Places) -> Option<u64> {
        matches!(query, Query::Value(table) if *table == TABLE).then(|| hash_of(&self.0))
    }
}

pub(crate) fn id_key(key: &RowKey) -> Option<&u32> {
    match key {
        RowKey::Id(id) => Some(id),
        _ => None,
    }
}

pub(crate) fn name_key(key: &RowKey) -> Option<&str> {
    match key {
        RowKey::Name(name) => Some(name),
        _ => None,
    }
}

#[cfg(test)]
#[path = "read_log_tests.rs"]
mod tests;
