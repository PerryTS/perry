//! What a module's lowering asked the whole-program stores.
//!
//! Four stores hold facts of the whole program: the layout plan
//! ([`crate::layout_ordinals`]), the prototype census and the shadow writes
//! ([`crate::proto_constants`]) and the class layouts
//! ([`crate::ProgramLayouts`]). A module reads a few answers of each. The
//! functions that answer it note every question with a hash of the answer in
//! the module's [`ReadLog`], so a cached object can be reused exactly when the
//! stores of this build still give those answers ([`changed_read`]): lowering
//! is a function of the module's own inputs and of what it was told.
//!
//! The log belongs to the module job, not to a thread: the job [`enter`]s it
//! and `codegen::callable_workers` hands it to the threads that lower the
//! module's callables. Where no log is entered (the births pre-pass, the seed
//! unit, the driver) nothing is noted.

use std::borrow::Borrow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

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
    /// The families whose parent chain reaches a class.
    Descending(u32),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RowKey {
    Id(u32),
    Name(String),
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
pub struct ReadLog(Arc<Mutex<HashMap<Query, u64>>>);

impl ReadLog {
    /// The log in one order, whichever thread asked first.
    pub fn reads(&self) -> Vec<(Query, u64)> {
        let reads = self.0.lock().unwrap_or_else(|e| e.into_inner());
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
    CURRENT.with(|current| {
        if let Some(log) = &*current.borrow() {
            let mut reads = log.0.lock().unwrap_or_else(|e| e.into_inner());
            reads.entry(query()).or_insert_with(answer);
        }
    })
}

/// The first noted question that the stores of this build answer differently.
/// `None`: the module would be told exactly what it was told then.
pub fn changed_read<'a>(
    reads: &'a [(Query, u64)],
    opts: &crate::CompileOptions,
) -> Option<&'a Query> {
    // Asking again is not a read of the module.
    let _unlogged = enter(None);
    let plan = crate::layout_ordinals::PlanIndex::of(&opts.program_layout_ordinals);
    reads
        .iter()
        .find(|(query, answer)| {
            let now = plan
                .answer(query)
                .or_else(|| crate::proto_constants::answer(query))
                .or_else(|| opts.program_layouts.answer(query));
            now != Some(*answer)
        })
        .map(|(query, _)| query)
}

/// A table of a whole-program store. Its rows are private: every access that
/// tells the reader something about them notes it. `TABLE` names the table in
/// the log.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Table<K, V, const TABLE: u8> {
    rows: BTreeMap<K, V>,
}

impl<K, V, const TABLE: u8> Table<K, V, TABLE> {
    pub const fn new() -> Self {
        Self {
            rows: BTreeMap::new(),
        }
    }
}

impl<K, V, const TABLE: u8> Default for Table<K, V, TABLE> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: std::fmt::Debug, V: std::fmt::Debug, const TABLE: u8> std::fmt::Debug
    for Table<K, V, TABLE>
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.rows.fmt(f)
    }
}

impl<K, V, const TABLE: u8> From<BTreeMap<K, V>> for Table<K, V, TABLE> {
    fn from(rows: BTreeMap<K, V>) -> Self {
        Self { rows }
    }
}

impl<K: Ord, V, const TABLE: u8> FromIterator<(K, V)> for Table<K, V, TABLE> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(rows: I) -> Self {
        Self {
            rows: rows.into_iter().collect(),
        }
    }
}

/// Building the store.
impl<K: Ord, V, const TABLE: u8> Table<K, V, TABLE> {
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
}

impl<K: Ord + Hash, V: Hash, const TABLE: u8> Table<K, V, TABLE> {
    pub fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Ord + AsRowKey + ?Sized,
    {
        let row = self.rows.get(key);
        note(|| Query::Row(TABLE, key.row_key()), || hash_of(&row));
        row
    }

    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Ord + AsRowKey + ?Sized,
    {
        let held = self.rows.contains_key(key);
        note(|| Query::Holds(TABLE, key.row_key()), || hash_of(&held));
        held
    }

    fn all(&self) -> &BTreeMap<K, V> {
        note(|| Query::AllRows(TABLE), || hash_of(&self.rows));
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
        self.all().is_empty()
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
            _ => None,
        }
    }
}

impl<K, V, Q, const TABLE: u8> std::ops::Index<&Q> for Table<K, V, TABLE>
where
    K: Ord + Hash + Borrow<Q>,
    V: Hash,
    Q: Ord + AsRowKey + ?Sized,
{
    type Output = V;
    fn index(&self, key: &Q) -> &V {
        self.get(key).expect("a row of the class layout table")
    }
}

impl<'a, K: Ord + Hash, V: Hash, const TABLE: u8> IntoIterator for &'a Table<K, V, TABLE> {
    type Item = (&'a K, &'a V);
    type IntoIter = std::collections::btree_map::Iter<'a, K, V>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// A [`Table`] of class ids without values.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct IdSet<const TABLE: u8>(Table<u32, (), TABLE>);

impl<const TABLE: u8> std::fmt::Debug for IdSet<TABLE> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.0.rows.keys()).finish()
    }
}

impl<const TABLE: u8> FromIterator<u32> for IdSet<TABLE> {
    fn from_iter<I: IntoIterator<Item = u32>>(ids: I) -> Self {
        Self(ids.into_iter().map(|id| (id, ())).collect())
    }
}

impl<const TABLE: u8> From<std::collections::BTreeSet<u32>> for IdSet<TABLE> {
    fn from(ids: std::collections::BTreeSet<u32>) -> Self {
        ids.into_iter().collect()
    }
}

impl<const TABLE: u8> IdSet<TABLE> {
    pub fn insert(&mut self, id: u32) -> bool {
        self.0.insert(id, ()).is_none()
    }
    pub fn clear(&mut self) {
        self.0.clear()
    }
    pub fn contains(&self, id: &u32) -> bool {
        self.0.contains_key(id)
    }
    pub fn iter(&self) -> impl Iterator<Item = &u32> {
        self.0.keys()
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub(crate) fn answer(&self, query: &Query) -> Option<u64> {
        self.0.answer(query, id_key)
    }
}

pub(crate) fn id_key(key: &RowKey) -> Option<&u32> {
    match key {
        RowKey::Id(id) => Some(id),
        RowKey::Name(_) => None,
    }
}

pub(crate) fn name_key(key: &RowKey) -> Option<&str> {
    match key {
        RowKey::Name(name) => Some(name),
        RowKey::Id(_) => None,
    }
}

#[cfg(test)]
#[path = "read_log_tests.rs"]
mod tests;
