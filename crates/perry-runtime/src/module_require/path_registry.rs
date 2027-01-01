//! Path-module registry: the once-only, waitable initialization state for
//! AOT-compiled modules that a runtime `require(absolutePath)` can load.
//!
//! Split out of `module_require.rs` for the 2000-line file cap; the FFI entry
//! points that drive it stay with the rest of the `require` surface.

/// State of one AOT-compiled module that can be loaded by runtime path.
///
/// `Initializing` carries the owner thread so a CommonJS cycle on that same
/// thread can observe the wrapper's partial `exports` object. The registry's
/// loader-wide logical owner prevents a second thread from claiming another
/// key while generated init code is active, so concurrent A <-> B loads cannot
/// form a wait cycle. Other callers wait for the final value or failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PathModuleStatus {
    Registered,
    Initializing(std::thread::ThreadId),
    Initialized,
    /// Every later `import` receives the exact same thrown JS value. Only a
    /// `require` of a CommonJS module runs its body again
    /// (`failed_evaluation::retry`).
    Failed(crate::exception::Caught),
}

/// A path entry as it was when its factory was called again
/// ([`PathModuleRegistry::begin_rerun`]).
pub(super) struct BeforeRerun {
    /// The body was still running.
    pub(super) nested: bool,
    pub(super) exports: Option<u64>,
    boundary: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PathModuleRequireError {
    Initializer(crate::exception::Caught),
    /// The module failed in an earlier load and has a factory: a `require`
    /// runs it again, anything else throws the error.
    FailedBefore(crate::exception::Caught),
    /// Defensive fail-closed result for a state that would otherwise make the
    /// logical loader owner wait on a foreign initializer.
    OwnershipConflict,
}

#[derive(Debug)]
struct PathModuleEntry {
    init_addr: Option<usize>,
    /// `Option` is the presence bit: `Some(TAG_UNDEFINED)` is a real,
    /// initialized CommonJS export and must not be confused with a miss.
    exports: Option<u64>,
    status: PathModuleStatus,
    /// A generated initializer claimed through `require_with`. Wrapper
    /// partial/final publication also runs for eagerly initialized modules, so
    /// `init_addr` alone cannot distinguish the two completion boundaries.
    active_claim: Option<std::thread::ThreadId>,
    /// The CommonJS wrapper's factory (a closure), handed over with the
    /// partial publication: a reload after `delete require.cache[path]` calls
    /// it. Never a property of any object.
    factory: Option<u64>,
    /// The address of the generated guard global of a guarded module init
    /// (`js_run_module_init_guarded`); 0 for every other record. The record
    /// is found by the guard's record number, never by its address.
    guard: usize,
    /// The module boundary the CommonJS body that published this path runs
    /// in: what a throw through that boundary forgets. 0: none yet.
    boundary: u64,
}

impl PathModuleEntry {
    fn registered(init_addr: Option<usize>, guard: usize) -> Self {
        Self {
            init_addr,
            exports: None,
            status: PathModuleStatus::Registered,
            active_claim: None,
            factory: None,
            guard,
            boundary: 0,
        }
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
    fn status_code(&self) -> u8 {
        match self.status {
            PathModuleStatus::Registered => 0,
            PathModuleStatus::Initializing(_) => 1,
            PathModuleStatus::Initialized => 2,
            PathModuleStatus::Failed(_) => 3,
        }
    }
}

/// One row of a program's module table (`js_register_path_module_table`): a
/// module a runtime `require(path)` can load, by its baked path, and its
/// generated `__init`. Codegen emits the table as a constant
/// `[N x { ptr, i64, ptr }]`, rows sorted by path bytes, one row per path.
#[repr(C)]
pub struct PathModuleRow {
    path: *const u8,
    len: i64,
    init: usize,
}

// SAFETY: rows are constant data of a loaded program image; nothing writes
// them, so any thread running that image may read them.
unsafe impl Sync for PathModuleRow {}

impl PathModuleRow {
    #[cfg(test)]
    pub(super) const fn new(path: &'static str, init: usize) -> Self {
        Self {
            path: path.as_ptr(),
            len: path.len() as i64,
            init,
        }
    }

    fn path(&self) -> &'static [u8] {
        // SAFETY: codegen emits `path`/`len` as a constant byte string of the
        // program image, which outlives every heap running it.
        unsafe { std::slice::from_raw_parts(self.path, self.len as usize) }
    }
}

/// A table row or record number that has no record on this heap yet.
const NO_RECORD: u32 = u32::MAX;

/// A program's module table as one heap uses it.
struct PathModuleTable {
    rows: &'static [PathModuleRow],
    /// Row -> this heap's record of it; empty until the table's first record.
    records: Vec<u32>,
}

impl PathModuleTable {
    /// The row a run-time path names. A row baked under the install-root mark
    /// (`--source-root-target @entry`; such rows sort last) is named by the
    /// path with the install root spelled out.
    fn find(&self, key: &str) -> Option<usize> {
        let search = |probe: &[u8]| self.rows.binary_search_by(|row| row.path().cmp(probe)).ok();
        if let Some(row) = search(key.as_bytes()) {
            return Some(row);
        }
        let mark = crate::install_root::INSTALL_ROOT_MARK;
        if !self
            .rows
            .last()
            .is_some_and(|row| row.path().starts_with(mark.as_bytes()))
        {
            return None;
        }
        let root = crate::install_root::install_root(self.rows.as_ptr().cast());
        search(crate::install_root::marked(key, root)?.as_bytes())
    }

    /// The run-time path of `row` (the inverse of [`Self::find`]).
    fn key(&self, row: usize) -> String {
        crate::install_root::resolve_bytes(self.rows[row].path(), self.rows.as_ptr().cast())
            .into_owned()
    }

    fn record(&self, row: usize) -> Option<u32> {
        self.records
            .get(row)
            .copied()
            .filter(|&record| record != NO_RECORD)
    }
}

/// How a caller names a module record.
#[derive(Clone, Copy, Debug)]
pub(super) enum ModuleRef<'a> {
    /// By run-time path: a table row, or a path no table holds.
    Path(&'a str),
    /// A guarded module evaluation (`js_run_module_init_guarded`): its record
    /// number, its evaluation body and its guard global.
    Guarded {
        number: u32,
        init_addr: usize,
        guard: usize,
    },
}

impl<'a> From<&'a str> for ModuleRef<'a> {
    fn from(key: &'a str) -> Self {
        ModuleRef::Path(key)
    }
}

impl<'a> From<&'a String> for ModuleRef<'a> {
    fn from(key: &'a String) -> Self {
        ModuleRef::Path(key)
    }
}

/// Which records [`PathModuleState::locate`] may make.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Create {
    /// Find only.
    No,
    /// Make the record of a module the program knows: a table row (its
    /// initializer is in the row) or a guarded evaluation.
    Known,
    /// Also make a record for a path no table holds (a CommonJS wrapper
    /// publishing its exports).
    Any,
}

#[derive(Default)]
struct PathModuleState {
    /// Every module record of this heap. A record keeps its index while it
    /// lives; a forgotten record is reset and its index reused (`free`).
    records: Vec<PathModuleEntry>,
    free: Vec<u32>,
    /// The program module tables this heap runs (one per program image).
    tables: Vec<PathModuleTable>,
    /// Guarded evaluation record number -> record.
    guarded: Vec<u32>,
    /// Records of paths no table holds, by path: CommonJS wrappers outside
    /// the tables publishing their exports, initializers registered at run
    /// time. Only a lookup by path consults it.
    // AHashState: one per-process seed. A std RandomState's keys advance per
    // construction, so its probe order depended on how many maps came before.
    named: std::collections::HashMap<String, u32, crate::fast_hash::AHashState>,
    /// Logical (not mutex) ownership of the lazy loader. While one thread is
    /// running generated init code, only that thread may claim another path.
    /// This composes concurrency with A -> B -> A cycles without ever holding
    /// the registry mutex across generated code.
    loader_owner: Option<std::thread::ThreadId>,
    loader_depth: usize,
    /// Every entry currently in `Initializing` belongs to this thread.
    /// Counting avoids scanning thousands of registered Next modules on each
    /// cold claim.
    initializing_owner: Option<std::thread::ThreadId>,
    initializing_count: usize,
    /// Eager CJS wrappers (by record) that have published partial exports, in
    /// nesting order. The native module-init exception boundary fails only the
    /// current wrapper, so an inner error that user code catches does not
    /// poison its caller.
    eager_initializers: Vec<(std::thread::ThreadId, u32, Option<u64>)>,
    module_boundaries: Vec<(std::thread::ThreadId, u64)>,
    next_module_boundary: u64,
}

impl PathModuleState {
    fn begin_initializing(&mut self, owner: std::thread::ThreadId) -> bool {
        match self.initializing_owner {
            Some(existing) if existing != owner => false,
            Some(_) => {
                self.initializing_count += 1;
                true
            }
            None => {
                self.initializing_owner = Some(owner);
                self.initializing_count = 1;
                true
            }
        }
    }

    fn finish_initializing(&mut self, owner: std::thread::ThreadId) {
        debug_assert_eq!(self.initializing_owner, Some(owner));
        debug_assert!(self.initializing_count > 0);
        self.initializing_count -= 1;
        if self.initializing_count == 0 {
            self.initializing_owner = None;
        }
    }

    fn finish_eager(&mut self, owner: std::thread::ThreadId, record: u32) {
        let index = self
            .eager_initializers
            .iter()
            .rposition(|(candidate_owner, candidate, _)| {
                *candidate_owner == owner && *candidate == record
            })
            .expect("completed eager path module was missing from the init stack");
        debug_assert_eq!(index + 1, self.eager_initializers.len());
        self.eager_initializers.remove(index);
    }

    /// The run-time path of a path record. A scan: for failures only.
    fn path_of(&self, record: u32) -> Option<String> {
        let row = self.tables.iter().find_map(|table| {
            let row = table.records.iter().position(|&r| r == record)?;
            Some(table.key(row))
        });
        row.or_else(|| {
            let named = self.named.iter().find(|&(_, &r)| r == record);
            named.map(|(key, _)| key.clone())
        })
    }

    fn current_module_boundary(&self, owner: std::thread::ThreadId) -> Option<u64> {
        self.module_boundaries
            .iter()
            .rfind(|(candidate_owner, _)| *candidate_owner == owner)
            .map(|(_, boundary)| *boundary)
    }

    fn new_record(&mut self, entry: PathModuleEntry) -> u32 {
        if let Some(record) = self.free.pop() {
            self.records[record as usize] = entry;
            return record;
        }
        self.records.push(entry);
        (self.records.len() - 1) as u32
    }

    /// Drop a record's state (its exports and factory stop being roots) and
    /// reuse its index. The caller has already unlinked it.
    fn release(&mut self, record: u32) {
        self.records[record as usize] = PathModuleEntry::registered(None, 0);
        self.free.push(record);
    }

    fn find_row(&self, key: &str) -> Option<(usize, usize)> {
        self.tables
            .iter()
            .enumerate()
            .find_map(|(table, t)| t.find(key).map(|row| (table, row)))
    }

    /// The record `module` names, making it as `create` allows.
    fn locate(&mut self, module: ModuleRef<'_>, create: Create) -> Option<u32> {
        match module {
            ModuleRef::Guarded {
                number,
                init_addr,
                guard,
            } => {
                let number = number as usize;
                if let Some(&record) = self.guarded.get(number)
                    && record != NO_RECORD
                {
                    return Some(record);
                }
                if create == Create::No {
                    return None;
                }
                if self.guarded.len() <= number {
                    self.guarded.resize(number + 1, NO_RECORD);
                }
                let record = self.new_record(PathModuleEntry::registered(Some(init_addr), guard));
                self.guarded[number] = record;
                Some(record)
            }
            ModuleRef::Path(key) => {
                if let Some((table, row)) = self.find_row(key) {
                    if let Some(record) = self.tables[table].record(row) {
                        return Some(record);
                    }
                    if create == Create::No {
                        return None;
                    }
                    let init = self.tables[table].rows[row].init;
                    let record = self.new_record(PathModuleEntry::registered(Some(init), 0));
                    let table = &mut self.tables[table];
                    if table.records.is_empty() {
                        table.records = vec![NO_RECORD; table.rows.len()];
                    }
                    table.records[row] = record;
                    return Some(record);
                }
                if let Some(&record) = self.named.get(key) {
                    return Some(record);
                }
                if create != Create::Any {
                    return None;
                }
                let record = self.new_record(PathModuleEntry::registered(None, 0));
                self.named.insert(key.to_owned(), record);
                Some(record)
            }
        }
    }

    /// Unlink and release the record `module` names, if any.
    #[cfg(test)]
    fn remove(&mut self, module: ModuleRef<'_>) {
        let record = match module {
            ModuleRef::Guarded { number, .. } => self
                .guarded
                .get_mut(number as usize)
                .map(|slot| std::mem::replace(slot, NO_RECORD))
                .filter(|&record| record != NO_RECORD),
            ModuleRef::Path(key) => match self.find_row(key) {
                Some((table, row)) => self.tables[table]
                    .records
                    .get_mut(row)
                    .map(|slot| std::mem::replace(slot, NO_RECORD))
                    .filter(|&record| record != NO_RECORD),
                None => self.named.remove(key),
            },
        };
        if let Some(record) = record {
            self.release(record);
        }
    }
}

/// Provider-visible path-module registry. App-only dylibs call these runtime
/// symbols through their undefined ABI references, so the state lives in the
/// separately loaded runtime provider rather than being duplicated per app.
/// One mutex protects logical loader ownership and export publication
/// atomically; it is always released before generated code runs.
pub(super) struct PathModuleRegistry {
    state: std::sync::Mutex<PathModuleState>,
    ready: std::sync::Condvar,
}

impl Default for PathModuleRegistry {
    fn default() -> Self {
        Self {
            state: std::sync::Mutex::new(PathModuleState::default()),
            ready: std::sync::Condvar::new(),
        }
    }
}

impl PathModuleRegistry {
    fn lock(&self) -> std::sync::MutexGuard<'_, PathModuleState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Make a program's module table this heap's. No record is made: a row
    /// gets one when it is first required or publishes its exports. The same
    /// table twice (a worker adopting its spawner's) is one table.
    pub(super) fn register_table(&self, rows: &'static [PathModuleRow]) {
        let mut state = self.lock();
        if state.tables.iter().any(|t| std::ptr::eq(t.rows, rows)) {
            return;
        }
        state.tables.push(PathModuleTable {
            rows,
            records: Vec::new(),
        });
    }

    /// Register one canonical path -> initializer mapping at run time (a path
    /// no table holds). The same mapping is idempotent. A second address for
    /// the same canonical file is rejected so an alias can never create a
    /// second logical module initialization.
    pub(super) fn register_init(&self, key: String, init_addr: usize) -> bool {
        let mut state = self.lock();
        if let Some((table, row)) = state.find_row(&key) {
            return state.tables[table].rows[row].init == init_addr;
        }
        if let Some(&record) = state.named.get(&key) {
            let entry = &mut state.records[record as usize];
            return match entry.init_addr {
                Some(existing) => existing == init_addr,
                None => {
                    entry.init_addr = Some(init_addr);
                    true
                }
            };
        }
        let record = state.new_record(PathModuleEntry::registered(Some(init_addr), 0));
        state.named.insert(key, record);
        true
    }

    /// The initializers a thread running this image needs: the program
    /// tables and the run-time registered paths.
    fn init_image(&self) -> PathInitImage {
        let state = self.lock();
        PathInitImage {
            tables: state.tables.iter().map(|t| t.rows).collect(),
            named: state
                .named
                .iter()
                .filter_map(|(key, &record)| {
                    state.records[record as usize]
                        .init_addr
                        .map(|init| (key.clone(), init))
                })
                .collect(),
        }
    }

    /// Publish the CommonJS module record before the wrapper body. The exports
    /// adapter unwraps its current `.exports` on each read, including cycles.
    /// Only same-thread recursive loads may observe it; unrelated waiters stay
    /// parked while the status is `Initializing`.
    /// The wrapper factory is retained for a reload.
    pub(super) fn register_partial(&self, key: String, exports: u64, factory: Option<u64>) -> bool {
        let current = std::thread::current().id();
        let mut state = self.lock();
        if state.loader_owner.is_some_and(|owner| owner != current)
            || state
                .initializing_owner
                .is_some_and(|owner| owner != current)
        {
            // Generated code on a second thread must not create a foreign
            // `Initializing` entry while the logical loader is owned. If
            // it did, the owner could wait for this entry while this
            // thread waits for the owner's module. The FFI caller turns
            // this rejection into a JS exception.
            return false;
        }
        let Some(record) = state.locate(ModuleRef::Path(&key), Create::Any) else {
            return false;
        };
        let boundary = state.current_module_boundary(current);
        let (began, eager) = {
            let entry = &mut state.records[record as usize];
            if matches!(entry.status, PathModuleStatus::Failed(_))
                || matches!(entry.status, PathModuleStatus::Initializing(owner) if owner != current)
            {
                return false;
            }
            entry.exports = Some(exports);
            if factory.is_some() {
                entry.factory = factory;
            }
            entry.boundary = boundary.unwrap_or(0);
            if entry.status == PathModuleStatus::Registered {
                entry.status = PathModuleStatus::Initializing(current);
                (true, entry.active_claim.is_none())
            } else {
                (false, false)
            }
        };
        if began {
            if !state.begin_initializing(current) {
                return false;
            }
            if eager {
                state.eager_initializers.push((current, record, boundary));
            }
        }
        true
    }

    /// Store the wrapper's final `module.exports`. Lazy modules remain owned by
    /// `require_with` until the generated init function returns (namespace
    /// population can still follow the CJS body). A wrapper running without an
    /// active lazy claim is eager, so this call is its completion boundary even
    /// if path lookup also registered the initializer's address.
    pub(super) fn register_final_exports(&self, key: String, exports: u64) -> bool {
        let current = std::thread::current().id();
        let (stored, completed_eager) = {
            let mut state = self.lock();
            let Some(record) = state.locate(ModuleRef::Path(&key), Create::Any) else {
                return false;
            };
            let (stored, completed_eager, finished_initializing) = {
                let entry = &mut state.records[record as usize];
                if matches!(entry.status, PathModuleStatus::Failed(_))
                    || entry.active_claim.is_some_and(|owner| owner != current)
                    || matches!(entry.status, PathModuleStatus::Initializing(owner) if owner != current)
                {
                    (false, false, false)
                } else {
                    entry.exports = Some(exports);
                    // Every CJS wrapper publishes a partial/final pair. A final
                    // store completes an eager execution, even when an init
                    // address was also registered for path lookup. A lazy claim
                    // remains `Initializing` until its generated init returns, so
                    // a later namespace-population throw is still cached.
                    let completed_eager = entry.active_claim.is_none();
                    let finished_initializing = completed_eager
                        && matches!(entry.status, PathModuleStatus::Initializing(_));
                    if completed_eager {
                        entry.status = PathModuleStatus::Initialized;
                    }
                    (true, completed_eager, finished_initializing)
                }
            };
            if finished_initializing {
                state.finish_eager(current, record);
                state.finish_initializing(current);
            }
            (stored, completed_eager)
        };
        if completed_eager {
            self.ready.notify_all();
        }
        stored
    }

    /// Forget the evaluation records of guarded module inits whose guard
    /// global lies in `[begin, end)`. For an embedder that restored an
    /// image's writable static state (its guards, module globals) and runs
    /// the image afresh in this heap: a new document of the same page in one
    /// process. The restored guards evaluate again under fresh record numbers;
    /// this drops the old records and the exports they keep. A record still
    /// initializing is kept (that module is running); returns how many
    /// records were forgotten.
    pub(super) fn forget_guarded_inits_in(&self, begin: usize, end: usize) -> usize {
        let mut state = self.lock();
        let mut forgotten = 0;
        for number in 0..state.guarded.len() {
            let record = state.guarded[number];
            if record == NO_RECORD {
                continue;
            }
            let entry = &state.records[record as usize];
            let inside = begin <= entry.guard && entry.guard < end;
            if inside && !matches!(entry.status, PathModuleStatus::Initializing(_)) {
                state.guarded[number] = NO_RECORD;
                state.release(record);
                forgotten += 1;
            }
        }
        forgotten
    }

    /// Forget the guarded evaluation that began first on this heap, and return
    /// its guard. `None` while it still runs, and when there is none.
    pub(super) fn forget_first_guarded_init(&self) -> Option<usize> {
        let mut state = self.lock();
        let number = state.guarded.iter().position(|&r| r != NO_RECORD)?;
        let record = state.guarded[number];
        let entry = &state.records[record as usize];
        if matches!(entry.status, PathModuleStatus::Initializing(_)) {
            return None;
        }
        let guard = entry.guard;
        state.guarded[number] = NO_RECORD;
        state.release(record);
        Some(guard)
    }

    pub(super) fn begin_module_boundary(&self) -> u64 {
        let current = std::thread::current().id();
        let mut state = self.lock();
        state.next_module_boundary = state.next_module_boundary.wrapping_add(1).max(1);
        let boundary = state.next_module_boundary;
        state.module_boundaries.push((current, boundary));
        boundary
    }

    /// Leave one generated module body. A normal return with a still-partial
    /// eager CJS wrapper (for example, a legal top-level CommonJS `return`)
    /// completes with those partial exports. An exceptional return caches the
    /// original throw. Lazy claims are deliberately absent from this stack and
    /// are completed by `require_with` instead.
    pub(super) fn finish_module_boundary(
        &self,
        boundary: u64,
        error: Option<crate::exception::Caught>,
    ) -> usize {
        let current = std::thread::current().id();
        let completed = {
            let mut state = self.lock();
            let boundary_index = state
                .module_boundaries
                .iter()
                .rposition(|(owner, candidate)| *owner == current && *candidate == boundary)
                .expect("generated module-init boundary stack became unbalanced");
            debug_assert!(
                state.module_boundaries[boundary_index + 1..]
                    .iter()
                    .all(|(owner, _)| *owner != current),
                "generated module-init boundaries must be LIFO per thread"
            );
            state.module_boundaries.remove(boundary_index);

            let mut records = Vec::new();
            state
                .eager_initializers
                .retain(|(owner, record, candidate)| {
                    if *owner == current && *candidate == Some(boundary) {
                        records.push(*record);
                        false
                    } else {
                        true
                    }
                });
            for &record in &records {
                let entry = &mut state.records[record as usize];
                debug_assert!(entry.active_claim.is_none());
                debug_assert!(
                    matches!(entry.status, PathModuleStatus::Initializing(owner) if owner == current)
                );
                if let Some(error) = error {
                    entry.exports = None;
                    entry.status = PathModuleStatus::Failed(error);
                } else {
                    entry.status = PathModuleStatus::Initialized;
                }
            }
            for _ in 0..records.len() {
                state.finish_initializing(current);
            }
            records.len()
        };
        if completed > 0 {
            self.ready.notify_all();
        }
        completed
    }

    /// Return the value of `module`, initializing it once when necessary.
    ///
    /// The callback is invoked with every registry lock released. Its error is
    /// cached without retry and replayed to all waiters. `Ok(None)` is a miss;
    /// `Ok(Some(TAG_UNDEFINED))` is an initialized module exporting undefined.
    pub(super) fn require_with<'a>(
        &self,
        module: impl Into<ModuleRef<'a>>,
        initialize: &dyn Fn(usize) -> Result<(), crate::exception::Caught>,
    ) -> Result<Option<u64>, PathModuleRequireError> {
        let module = module.into();
        let current = std::thread::current().id();
        let (init_addr, record) = loop {
            let mut state = self.lock();
            let Some(record) = state.locate(module, Create::Known) else {
                return Ok(None);
            };
            let entry = &mut state.records[record as usize];
            match entry.status {
                PathModuleStatus::Initialized => return Ok(entry.exports),
                PathModuleStatus::Failed(error) if entry.factory.is_some() => {
                    return Err(PathModuleRequireError::FailedBefore(error));
                }
                PathModuleStatus::Failed(error) => {
                    return Err(PathModuleRequireError::Initializer(error));
                }
                PathModuleStatus::Initializing(owner) if owner == current => {
                    // CommonJS cycle: the owner sees its own partial exports.
                    return Ok(entry.exports);
                }
                PathModuleStatus::Initializing(_) => {
                    if state.loader_owner == Some(current) {
                        return Err(PathModuleRequireError::OwnershipConflict);
                    }
                    drop(
                        self.ready
                            .wait(state)
                            .unwrap_or_else(std::sync::PoisonError::into_inner),
                    );
                }
                PathModuleStatus::Registered => {
                    let Some(addr) = entry.init_addr else {
                        return Ok(entry.exports);
                    };
                    if state
                        .initializing_owner
                        .is_some_and(|owner| owner != current)
                    {
                        // An eager initializer started without a lazy-loader
                        // claim. Let it finish before granting ownership; it
                        // can recursively claim the loader itself without
                        // forming an A-waits-B / B-waits-A cycle.
                        drop(
                            self.ready
                                .wait(state)
                                .unwrap_or_else(std::sync::PoisonError::into_inner),
                        );
                        continue;
                    }
                    match state.loader_owner {
                        Some(owner) if owner != current => {
                            drop(
                                self.ready
                                    .wait(state)
                                    .unwrap_or_else(std::sync::PoisonError::into_inner),
                            );
                            continue;
                        }
                        Some(_) => state.loader_depth += 1,
                        None => {
                            state.loader_owner = Some(current);
                            state.loader_depth = 1;
                        }
                    }
                    let entry = &mut state.records[record as usize];
                    entry.status = PathModuleStatus::Initializing(current);
                    entry.active_claim = Some(current);
                    assert!(state.begin_initializing(current));
                    break (addr, record);
                }
            }
        };

        // Never hold the registry lock across generated module code. That code
        // self-registers exports and may recursively require another path.
        // The record stays put meanwhile: an `Initializing` record is never
        // forgotten.
        let outcome = initialize(init_addr);
        let result = {
            let mut state = self.lock();
            let entry = &mut state.records[record as usize];
            debug_assert_eq!(entry.active_claim, Some(current));
            entry.active_claim = None;
            let result = match outcome {
                Ok(()) => {
                    entry.status = PathModuleStatus::Initialized;
                    Ok(entry.exports)
                }
                Err(error) => {
                    entry.exports = None;
                    entry.status = PathModuleStatus::Failed(error);
                    Err(PathModuleRequireError::Initializer(error))
                }
            };
            state.finish_initializing(current);
            debug_assert_eq!(state.loader_owner, Some(current));
            debug_assert!(state.loader_depth > 0);
            state.loader_depth -= 1;
            if state.loader_depth == 0 {
                state.loader_owner = None;
            }
            result
        };
        self.ready.notify_all();
        result
    }

    /// The CommonJS records the bodies of `boundary` published and have not
    /// finished: `(path, record value)`. Asked when it throws.
    pub(super) fn unfinished_publications(&self, boundary: u64) -> Vec<(String, u64)> {
        let state = self.lock();
        let unfinished = |entry: &PathModuleEntry| {
            entry.boundary == boundary && matches!(entry.status, PathModuleStatus::Initializing(_))
        };
        let mut found = Vec::new();
        for (record, entry) in state.records.iter().enumerate() {
            if let (true, Some(exports)) = (unfinished(entry), entry.exports)
                && let Some(path) = state.path_of(record as u32)
            {
                found.push((path, exports));
            }
        }
        found
    }

    /// The factory of `key` is about to run again: the entry takes a new
    /// publication, as before its first run. While that body is still
    /// running (it removed its own cache entry and was required again) the
    /// entry stays with the outer run.
    pub(super) fn begin_rerun(&self, key: &str) -> Option<BeforeRerun> {
        let mut state = self.lock();
        let record = state.locate(ModuleRef::Path(key), Create::No)?;
        let entry = &mut state.records[record as usize];
        let nested = matches!(entry.status, PathModuleStatus::Initializing(_));
        if !nested {
            entry.status = PathModuleStatus::Registered;
        }
        Some(BeforeRerun {
            nested,
            exports: entry.exports,
            boundary: entry.boundary,
        })
    }

    /// The factory of `key` returned, or threw `error`. `before.exports` is
    /// the caller's rooted value. A run that published itself has settled
    /// its entry; the outer run gets its entry back when the inner one threw.
    pub(super) fn end_rerun(
        &self,
        key: &str,
        before: BeforeRerun,
        error: Option<crate::exception::Caught>,
    ) {
        let mut state = self.lock();
        let Some(record) = state.locate(ModuleRef::Path(key), Create::No) else {
            return;
        };
        let entry = &mut state.records[record as usize];
        if before.nested {
            entry.boundary = before.boundary;
            if error.is_some() {
                entry.exports = before.exports;
            }
        } else if entry.status == PathModuleStatus::Registered {
            entry.status = match error {
                Some(error) => PathModuleStatus::Failed(error),
                None => PathModuleStatus::Initialized,
            };
        }
    }

    /// Resolution tests presence without executing initializers or reading
    /// exports. Uninitialized and failed compiled modules still have a path.
    pub(super) fn contains_registered(&self, key: &str) -> bool {
        let state = self.lock();
        state.find_row(key).is_some() || state.named.contains_key(key)
    }

    /// The one module whose path ends with the components of `tail`.
    pub(super) fn only_path_ending(&self, tail: &std::path::Path) -> Option<std::path::PathBuf> {
        let state = self.lock();
        let rows = state
            .tables
            .iter()
            .flat_map(|table| (0..table.rows.len()).map(|row| table.key(row)));
        let mut found = rows
            .chain(state.named.keys().cloned())
            .map(std::path::PathBuf::from)
            .filter(|path| path.ends_with(tail));
        let path = found.next()?;
        found.all(|other| other == path).then_some(path)
    }

    pub(super) fn has_exports(&self, key: &str) -> bool {
        self.published_exports(key).is_some()
    }

    /// Non-initializing read of a published value. A `Failed` entry reports a
    /// miss so the caller falls through to its own error path rather than
    /// handing back a value the initializer never finished producing.
    pub(super) fn published_exports(&self, key: &str) -> Option<u64> {
        let mut state = self.lock();
        let record = state.locate(ModuleRef::Path(key), Create::No)?;
        let entry = &state.records[record as usize];
        if matches!(entry.status, PathModuleStatus::Failed(_)) {
            None
        } else {
            entry.exports
        }
    }

    /// The factory the wrapper of `key` handed over, if any.
    pub(super) fn factory(&self, key: &str) -> Option<u64> {
        let mut state = self.lock();
        let record = state.locate(ModuleRef::Path(key), Create::No)?;
        state.records[record as usize].factory
    }

    pub(super) fn scan_roots(&self, visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
        let mut state = crate::gc::lock_gc_root_registry(&self.state);
        for entry in state.records.iter_mut() {
            if let Some(exports) = entry.exports.as_mut() {
                visitor.visit_nanbox_u64_slot(exports);
            }
            if let Some(factory) = entry.factory.as_mut() {
                visitor.visit_nanbox_u64_slot(factory);
            }
            if let PathModuleStatus::Failed(error) = &mut entry.status {
                error.scan_roots(visitor);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn remove_for_test<'a>(&self, module: impl Into<ModuleRef<'a>>) {
        self.lock().remove(module.into());
    }
}

/// This thread's module initializers, to hand to a thread it spawns that runs
/// the same image. Opaque: the only thing to do with it is
/// [`adopt_path_init_image`] on the spawned thread before it runs any JS.
#[derive(Clone)]
pub struct PathInitImage {
    tables: Vec<&'static [PathModuleRow]>,
    named: Vec<(String, usize)>,
}

/// Capture this thread's initializers for a worker it is about to spawn. The
/// tables and addresses are constant data and code of this image, so they are
/// valid on any thread running it; the exports stay per-heap and are never
/// handed over.
pub fn current_path_init_image() -> PathInitImage {
    MODULE_PATH_REGISTRY.with(|registry| registry.init_image())
}

/// Install the spawning thread's initializers on this thread. A worker runs
/// only its entry's `__init`, never `perry_module_init`, so it registers no
/// table itself; without the spawner's, a runtime `require` of a Deferred
/// module (one reached only through a function-local or conditional
/// `require`) throws `MODULE_NOT_FOUND` for a module the main thread loads.
/// An initializer this thread already has for a path wins.
pub fn adopt_path_init_image(image: PathInitImage) {
    MODULE_PATH_REGISTRY.with(|registry| {
        for rows in image.tables {
            registry.register_table(rows);
        }
        for (key, init_addr) in image.named {
            let _ = registry.register_init(key, init_addr);
        }
    });
}

crate::perry_thread_local! {
    /// Per-heap, not per-process. `PathModuleEntry::exports` holds NaN-boxed
    /// pointers into the arena of the thread that produced them, and both the
    /// arena and the mutable-root scanners are thread-local — so a
    /// process-global table would hand one heap's pointer to another heap's
    /// collector. One table per runtime thread keeps every entry's referent in
    /// the same heap as the scanner that rewrites it, which is what lets a
    /// single process host more than one Perry application.
    ///
    /// Keyed by THREAD, not by [`crate::agent::AgentId`], even though #6294
    /// established agent tagging for the cross-thread queues. The two are
    /// keyed differently on purpose:
    ///
    /// - An agent tags *queued work* so a drain can tell whose pointers it may
    ///   touch. A thread with no agent of its own resolves to `PRIMARY_AGENT`
    ///   because it is a pump acting for the primary heap.
    /// - This table instead holds pointers into an *arena*, and the arena is
    ///   itself a `thread_local!` (`thread.rs`). Thread is therefore exactly
    ///   the domain those pointers live and die in.
    ///
    /// The distinction is load-bearing for embedders: a Coop app thread is a
    /// plain `std::thread::spawn`, not a `perry/thread` worker, so it never
    /// calls `enter_worker_agent()` and every such thread resolves to
    /// `PRIMARY_AGENT`. Agent-keying would hand all of a host's apps one
    /// shared table.
    pub(super) static MODULE_PATH_REGISTRY: PathModuleRegistry = PathModuleRegistry::default();
}

/// `PERRY_GC_CENSUS`: the module path registry (its records, the per-table
/// and per-number record indexes, and one path `String` per record of a path
/// no table holds).
pub(crate) fn path_registry_census() -> Vec<crate::gc::census::SideTableRow> {
    use crate::gc::census::map_bytes;
    MODULE_PATH_REGISTRY.with(|registry| {
        let Ok(state) = registry.state.lock() else {
            return Vec::new();
        };
        let inner: usize = state.named.keys().map(|k| k.capacity()).sum();
        let indexes: usize = state
            .tables
            .iter()
            .map(|t| t.records.capacity() * 4)
            .sum::<usize>()
            + (state.guarded.capacity() + state.free.capacity()) * 4;
        vec![(
            "module.path_registry",
            state.records.len() - state.free.len(),
            state.records.capacity() * std::mem::size_of::<PathModuleEntry>()
                + map_bytes(&state.named)
                + inner
                + indexes,
        )]
    })
}

/// The path an initializer address is registered under (the SNAP census
/// check run names an init by its address).
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(super) fn key_of_init_addr(addr: usize) -> Option<String> {
    MODULE_PATH_REGISTRY.with(|registry| {
        let state = registry.lock();
        for table in &state.tables {
            if let Some(row) = table.rows.iter().position(|row| row.init == addr) {
                return Some(table.key(row));
            }
        }
        state
            .named
            .iter()
            .find(|&(_, &record)| state.records[record as usize].init_addr == Some(addr))
            .map(|(key, _)| key.clone())
    })
}

impl PathModuleRegistry {
    /// (key, init address, status 0 registered / 1 initializing / 2 initialized / 3 failed,
    /// exports bits, factory bits) of every record, sorted by key. A record's
    /// key is its path, or `"\0module-init:<number hex>"` for a guarded
    /// evaluation.
    #[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
    pub(super) fn snap_image_entries(
        &self,
    ) -> Vec<(String, Option<usize>, u8, Option<u64>, Option<u64>)> {
        let state = self.lock();
        let mut v = Vec::new();
        let mut push = |key: String, record: u32| {
            let e = &state.records[record as usize];
            v.push((key, e.init_addr, e.status_code(), e.exports, e.factory));
        };
        for table in &state.tables {
            for row in 0..table.records.len() {
                if let Some(record) = table.record(row) {
                    push(table.key(row), record);
                }
            }
        }
        for (number, &record) in state.guarded.iter().enumerate() {
            if record != NO_RECORD {
                push(format!("\0module-init:{number:x}"), record);
            }
        }
        for (key, &record) in &state.named {
            push(key.clone(), record);
        }
        crate::cold_sort::sort_by(&mut v, |a, b| a.0.cmp(&b.0));
        v
    }
}

#[cfg(test)]
mod path_module_registry_tests {
    fn caught(bits: u64) -> crate::exception::Caught {
        crate::exception::catch_thrown(|| {
            crate::exception::throw_program_value(f64::from_bits(bits))
        })
        .unwrap_err()
    }

    use super::super::canonicalize_module_path;
    use super::*;
    use crate::value::TAG_UNDEFINED;
    use std::sync::{
        Arc, Barrier, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };

    struct InitGate {
        entered: mpsc::Sender<usize>,
        released: Mutex<std::collections::HashSet<usize>>,
        ready: Condvar,
    }

    impl InitGate {
        fn enter_and_wait(&self, addr: usize) {
            self.entered.send(addr).unwrap();
            let mut released = self.released.lock().unwrap();
            while !released.contains(&addr) {
                released = self.ready.wait(released).unwrap();
            }
        }

        fn release(&self, addr: usize) {
            self.released.lock().unwrap().insert(addr);
            self.ready.notify_all();
        }
    }

    fn initialize_two_key_cycle(
        registry: &PathModuleRegistry,
        gate: &InitGate,
        calls: &[AtomicUsize; 2],
        partial_observations: &AtomicUsize,
        addr: usize,
    ) -> Result<(), crate::exception::Caught> {
        gate.enter_and_wait(addr);
        let (key, other_key, partial, other_partial, final_value, call_index) = match addr {
            31 => ("a.js", "b.js", 0xA1, 0xB1, 0xA2, 0),
            37 => ("b.js", "a.js", 0xB1, 0xA1, 0xB2, 1),
            _ => panic!("unexpected initializer address {addr}"),
        };
        calls[call_index].fetch_add(1, Ordering::Relaxed);
        assert!(registry.register_partial(key.into(), partial, None));
        let observed = registry.require_with(other_key, &|next_addr| {
            initialize_two_key_cycle(registry, gate, calls, partial_observations, next_addr)
        });
        let observed = match observed {
            Ok(value) => value,
            Err(
                PathModuleRequireError::Initializer(error)
                | PathModuleRequireError::FailedBefore(error),
            ) => return Err(error),
            Err(PathModuleRequireError::OwnershipConflict) => {
                panic!("loader serialization admitted a cross-owner cycle")
            }
        };
        if observed == Some(other_partial) {
            partial_observations.fetch_add(1, Ordering::Relaxed);
        }
        assert!(registry.register_final_exports(key.into(), final_value));
        Ok(())
    }

    #[test]
    fn forgotten_guarded_init_evaluates_again() {
        // Records as js_run_module_init_guarded names them: the guard's record
        // number; the guard global's address is kept on the record.
        let registry = PathModuleRegistry::default();
        let guarded = |number, init_addr, guard| ModuleRef::Guarded {
            number,
            init_addr,
            guard,
        };
        let inside = guarded(1, 41, 0x1000);
        let outside = guarded(2, 43, 0x3000);
        let calls = AtomicUsize::new(0);
        let run = |_: usize| -> Result<(), crate::exception::Caught> {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok(())
        };
        for module in [inside, outside] {
            assert!(registry.require_with(module, &run).is_ok());
        }
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        // Initialized records do not run again.
        assert!(registry.require_with(inside, &run).is_ok());
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        // Forget the guard range [0x1000, 0x2000): only `inside` evaluates
        // again (a restored guard registers under a fresh record number).
        assert_eq!(registry.forget_guarded_inits_in(0x1000, 0x2000), 1);
        assert_eq!(registry.lock().locate(inside, Create::No), None);
        let again = guarded(3, 41, 0x1000);
        assert!(registry.require_with(again, &run).is_ok());
        assert!(registry.require_with(outside, &run).is_ok());
        assert_eq!(calls.load(Ordering::Relaxed), 3);
        // The first record that is left evaluates again under its own number.
        assert_eq!(registry.forget_first_guarded_init(), Some(0x3000));
        assert!(registry.require_with(outside, &run).is_ok());
        assert!(registry.require_with(again, &run).is_ok());
        assert_eq!(calls.load(Ordering::Relaxed), 4);
        // Records without a guard (path-keyed) are never touched.
        assert!(registry.register_init("route.js".into(), 47));
        assert_eq!(registry.forget_guarded_inits_in(0, usize::MAX), 2);
        assert!(registry.contains_registered("route.js"));
        // The forgotten records' slots are reused, not grown.
        assert_eq!(registry.lock().records.len(), 3);
    }

    #[test]
    fn recursive_load_observes_partial_exports_without_reentering_init() {
        let registry = PathModuleRegistry::default();
        assert!(registry.register_init("route.js".into(), 7));
        let calls = AtomicUsize::new(0);

        let result = registry
            .require_with("route.js", &|addr| {
                assert_eq!(addr, 7);
                calls.fetch_add(1, Ordering::Relaxed);
                assert!(registry.register_partial("route.js".into(), 0xA1, None));
                let recursive = registry.require_with("route.js", &|_| {
                    panic!("recursive load must not execute the initializer")
                });
                let recursive =
                    recursive.expect("same-owner recursive load must return partial exports");
                assert_eq!(recursive, Some(0xA1));
                assert!(registry.register_final_exports("route.js".into(), 0xA2));
                Ok(())
            })
            .unwrap();

        assert_eq!(result, Some(0xA2));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn concurrent_first_load_runs_one_initializer_and_publishes_one_value() {
        const THREADS: usize = 20;
        let registry = Arc::new(PathModuleRegistry::default());
        assert!(registry.register_init("chunk.js".into(), 11));
        let starts = Arc::new(Barrier::new(THREADS + 1));
        let init_entered = Arc::new(Barrier::new(2));
        let release_init = Arc::new(Barrier::new(2));
        let calls = Arc::new(AtomicUsize::new(0));

        let mut workers = Vec::new();
        for _ in 0..THREADS {
            let registry = Arc::clone(&registry);
            let starts = Arc::clone(&starts);
            let init_entered = Arc::clone(&init_entered);
            let release_init = Arc::clone(&release_init);
            let calls = Arc::clone(&calls);
            workers.push(std::thread::spawn(move || {
                starts.wait();
                registry.require_with("chunk.js", &|addr| {
                    assert_eq!(addr, 11);
                    calls.fetch_add(1, Ordering::Relaxed);
                    assert!(registry.register_partial("chunk.js".into(), 0xB1, None));
                    init_entered.wait();
                    release_init.wait();
                    assert!(registry.register_final_exports("chunk.js".into(), 0xB2));
                    Ok(())
                })
            }));
        }

        starts.wait();
        init_entered.wait();
        release_init.wait();
        for worker in workers {
            assert_eq!(worker.join().unwrap().unwrap(), Some(0xB2));
        }
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn opposite_concurrent_cycle_serializes_generated_init_and_completes() {
        let registry = Arc::new(PathModuleRegistry::default());
        assert!(registry.register_init("a.js".into(), 31));
        assert!(registry.register_init("b.js".into(), 37));
        let starts = Arc::new(Barrier::new(3));
        let (entered_tx, entered_rx) = mpsc::channel();
        let gate = Arc::new(InitGate {
            entered: entered_tx,
            released: Mutex::new(std::collections::HashSet::new()),
            ready: Condvar::new(),
        });
        let calls = Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
        let partial_observations = Arc::new(AtomicUsize::new(0));
        let (result_tx, result_rx) = mpsc::channel();

        let mut workers = Vec::new();
        for (key, expected) in [("a.js", 0xA2), ("b.js", 0xB2)] {
            let registry = Arc::clone(&registry);
            let starts = Arc::clone(&starts);
            let gate = Arc::clone(&gate);
            let calls = Arc::clone(&calls);
            let partial_observations = Arc::clone(&partial_observations);
            let result_tx = result_tx.clone();
            workers.push(std::thread::spawn(move || {
                starts.wait();
                let result = registry.require_with(key, &|addr| {
                    initialize_two_key_cycle(&registry, &gate, &calls, &partial_observations, addr)
                });
                result_tx.send((expected, result)).unwrap();
            }));
        }
        drop(result_tx);

        starts.wait();
        let first = entered_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("one thread must claim the logical loader");
        assert!(
            entered_rx
                .recv_timeout(std::time::Duration::from_millis(200))
                .is_err(),
            "opposite keys ran generated init concurrently and can deadlock"
        );
        gate.release(first);
        let nested = entered_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("the loader owner must recursively initialize the opposite key");
        assert_ne!(nested, first);
        gate.release(nested);

        for _ in 0..2 {
            let (expected, result) = result_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("A <-> B concurrent load did not complete within the bound");
            assert_eq!(result.unwrap(), Some(expected));
        }
        for worker in workers {
            worker.join().unwrap();
        }
        assert_eq!(calls[0].load(Ordering::Relaxed), 1);
        assert_eq!(calls[1].load(Ordering::Relaxed), 1);
        assert_eq!(partial_observations.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn foreign_partial_publication_is_rejected_while_loader_is_owned() {
        let registry = Arc::new(PathModuleRegistry::default());
        assert!(registry.register_init("a.js".into(), 41));
        assert!(registry.register_init("b.js".into(), 43));
        let (entered_tx, entered_rx) = mpsc::channel();
        let release = Arc::new(Barrier::new(2));

        let worker_registry = Arc::clone(&registry);
        let worker_release = Arc::clone(&release);
        let worker = std::thread::spawn(move || {
            worker_registry.require_with("a.js", &|addr| {
                assert_eq!(addr, 41);
                assert!(worker_registry.register_partial("a.js".into(), 0xA1, None));
                entered_tx.send(()).unwrap();
                worker_release.wait();
                assert_eq!(
                    worker_registry.require_with("b.js", &|nested_addr| {
                        assert_eq!(nested_addr, 43);
                        assert!(worker_registry.register_partial("b.js".into(), 0xB1, None));
                        assert!(worker_registry.register_final_exports("b.js".into(), 0xB2));
                        Ok(())
                    }),
                    Ok(Some(0xB2))
                );
                assert!(worker_registry.register_final_exports("a.js".into(), 0xA2));
                Ok(())
            })
        });

        entered_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("loader owner did not enter generated initialization");
        assert!(
            !registry.register_partial("b.js".into(), 0xDEAD, None),
            "a foreign initializer must not publish while the loader is owned"
        );
        release.wait();
        assert_eq!(worker.join().unwrap(), Ok(Some(0xA2)));
    }

    #[test]
    fn registered_initializer_can_complete_through_an_eager_wrapper_pair() {
        let registry = PathModuleRegistry::default();
        assert!(registry.register_init("eager.js".into(), 47));
        assert!(registry.register_partial("eager.js".into(), 0xE1, None));
        assert!(registry.register_final_exports("eager.js".into(), 0xE2));
        assert_eq!(
            registry.require_with("eager.js", &|_| panic!(
                "eager module must already be complete"
            )),
            Ok(Some(0xE2))
        );
    }

    #[test]
    fn eager_wrapper_throw_replaces_partial_exports_and_wakes_waiters() {
        let registry = Arc::new(PathModuleRegistry::default());
        assert!(registry.register_init("eager-throws.js".into(), 49));
        let boundary = registry.begin_module_boundary();
        assert!(registry.register_partial("eager-throws.js".into(), 0xE1, None));

        let (waiting_tx, waiting_rx) = mpsc::channel();
        let (result_tx, result_rx) = mpsc::channel();
        let waiter_registry = Arc::clone(&registry);
        let waiter = std::thread::spawn(move || {
            waiting_tx.send(()).unwrap();
            let result = waiter_registry.require_with("eager-throws.js", &|_| {
                panic!("a waiter must not retry the eager initializer")
            });
            result_tx.send(result).unwrap();
        });
        waiting_rx.recv().unwrap();
        assert!(
            result_rx
                .recv_timeout(std::time::Duration::from_millis(100))
                .is_err(),
            "the foreign waiter returned partial exports instead of waiting"
        );

        assert_eq!(
            registry.finish_module_boundary(boundary, Some(caught(0xBAD))),
            1
        );
        assert_eq!(
            result_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .expect("eager failure did not wake the waiting require"),
            Err(PathModuleRequireError::Initializer(caught(0xBAD)))
        );
        waiter.join().unwrap();
        assert_eq!(
            registry.require_with("eager-throws.js", &|_| {
                panic!("failed eager module must not retry")
            }),
            Err(PathModuleRequireError::Initializer(caught(0xBAD)))
        );
        let state = registry.lock();
        assert_eq!(state.initializing_count, 0);
        assert_eq!(state.initializing_owner, None);
    }

    #[test]
    fn caught_nested_eager_failure_does_not_poison_outer_wrapper() {
        let registry = PathModuleRegistry::default();
        assert!(registry.register_init("outer.js".into(), 51));
        assert!(registry.register_init("inner.js".into(), 53));
        let outer_boundary = registry.begin_module_boundary();
        assert!(registry.register_partial("outer.js".into(), 0xA1, None));
        let inner_boundary = registry.begin_module_boundary();
        assert!(registry.register_partial("inner.js".into(), 0xB1, None));

        assert_eq!(
            registry.finish_module_boundary(inner_boundary, Some(caught(0xBAD))),
            1
        );
        assert!(registry.register_final_exports("outer.js".into(), 0xA2));
        assert_eq!(registry.finish_module_boundary(outer_boundary, None), 0);
        assert_eq!(
            registry.require_with("inner.js", &|_| panic!("inner failure must be cached")),
            Err(PathModuleRequireError::Initializer(caught(0xBAD)))
        );
        assert_eq!(
            registry.require_with("outer.js", &|_| panic!("outer module completed eagerly")),
            Ok(Some(0xA2))
        );
        let state = registry.lock();
        assert_eq!(state.initializing_count, 0);
        assert!(state.eager_initializers.is_empty());
    }

    const FACTORY: u64 = 0xFAC;

    /// One run of a CommonJS body that publishes `record`, inside its module
    /// boundary; `error`: it throws before its end.
    fn run_body(
        registry: &PathModuleRegistry,
        path: &str,
        record: u64,
        error: Option<crate::exception::Caught>,
    ) {
        let boundary = registry.begin_module_boundary();
        assert!(registry.register_partial(path.into(), record, Some(FACTORY)));
        assert_eq!(
            registry.unfinished_publications(boundary),
            vec![(path.to_owned(), record)]
        );
        if error.is_none() {
            assert!(registry.register_final_exports(path.into(), record));
            assert!(registry.unfinished_publications(boundary).is_empty());
        }
        registry.finish_module_boundary(boundary, error);
    }

    fn no_run(_: usize) -> Result<(), crate::exception::Caught> {
        panic!("only the factory may run again")
    }

    #[test]
    fn a_failed_commonjs_module_runs_again_and_its_import_does_not() {
        let registry = PathModuleRegistry::default();
        let module = ModuleRef::Guarded {
            number: 1,
            init_addr: 91,
            guard: 92,
        };
        let first = caught(0xBAD);
        assert_eq!(
            registry.require_with(module, &|_| {
                run_body(&registry, "lib.js", 0xA1, Some(first));
                Err(first)
            }),
            Err(PathModuleRequireError::Initializer(first))
        );
        let second = caught(0xBAE);
        for (error, seen) in [(Some(second), first), (None, second)] {
            assert_eq!(registry.published_exports("lib.js"), None);
            assert_eq!(
                registry.require_with("lib.js", &no_run),
                Err(PathModuleRequireError::FailedBefore(seen))
            );
            assert_eq!(registry.factory("lib.js"), Some(FACTORY));
            let before = registry.begin_rerun("lib.js").expect("a path entry");
            assert!(!before.nested);
            run_body(&registry, "lib.js", 0xA2, error);
            registry.end_rerun("lib.js", before, error);
        }
        assert_eq!(registry.require_with("lib.js", &no_run), Ok(Some(0xA2)));
        // The guarded evaluation, an `import`, keeps the first error.
        assert_eq!(
            registry.require_with(module, &no_run),
            Err(PathModuleRequireError::Initializer(first))
        );
        let state = registry.lock();
        assert!(state.eager_initializers.is_empty() && state.module_boundaries.is_empty());
        assert_eq!(state.initializing_count, 0);
    }

    #[test]
    fn a_module_without_a_factory_repeats_its_error() {
        let registry = PathModuleRegistry::default();
        assert!(registry.register_init("esm.mjs".into(), 93));
        let error = caught(0xBAD);
        for _ in 0..2 {
            assert_eq!(
                registry.require_with("esm.mjs", &|_| Err(error)),
                Err(PathModuleRequireError::Initializer(error))
            );
        }
    }

    /// The body removed its own cache entry and was required again: a throw
    /// of the inner run leaves the entry to the outer one.
    #[test]
    fn a_run_inside_a_run_gives_the_entry_back_when_it_throws() {
        let registry = PathModuleRegistry::default();
        let outer = registry.begin_module_boundary();
        assert!(registry.register_partial("lib.js".into(), 0xA1, Some(FACTORY)));
        let before = registry.begin_rerun("lib.js").expect("a path entry");
        assert!(before.nested);
        let error = caught(0xBAD);
        run_body(&registry, "lib.js", 0xA2, Some(error));
        registry.end_rerun("lib.js", before, Some(error));
        assert_eq!(registry.published_exports("lib.js"), Some(0xA1));
        assert_eq!(
            registry.unfinished_publications(outer),
            vec![("lib.js".to_owned(), 0xA1)]
        );
        registry.finish_module_boundary(outer, Some(error));
        assert_eq!(
            registry.require_with("lib.js", &no_run),
            Err(PathModuleRequireError::FailedBefore(error))
        );
        assert_eq!(registry.lock().initializing_count, 0);
    }

    #[test]
    fn lazy_inner_boundary_does_not_consume_outer_eager_wrapper() {
        let registry = PathModuleRegistry::default();
        assert!(registry.register_init("outer.js".into(), 55));
        let outer_boundary = registry.begin_module_boundary();
        assert!(registry.register_partial("outer.js".into(), 0xA1, None));

        // A lazily claimed inner module does not enter the eager stack. Its
        // native catch must leave the outer wrapper available to catch or
        // complete independently.
        let inner_boundary = registry.begin_module_boundary();
        assert_eq!(
            registry.finish_module_boundary(inner_boundary, Some(caught(0xBAD))),
            0
        );
        assert!(registry.register_final_exports("outer.js".into(), 0xA2));
        assert_eq!(registry.finish_module_boundary(outer_boundary, None), 0);
        assert_eq!(
            registry.require_with("outer.js", &|_| panic!("outer module completed eagerly")),
            Ok(Some(0xA2))
        );
    }

    #[test]
    fn eager_top_level_return_completes_with_partial_exports() {
        let registry = PathModuleRegistry::default();
        assert!(registry.register_init("returns.js".into(), 57));
        let boundary = registry.begin_module_boundary();
        assert!(registry.register_partial("returns.js".into(), 0xC1, None));
        assert_eq!(registry.finish_module_boundary(boundary, None), 1);
        assert_eq!(
            registry.require_with("returns.js", &|_| {
                panic!("a normally returned eager wrapper must not retry")
            }),
            Ok(Some(0xC1))
        );
    }

    /// Each runtime thread owns its own table. An entry published on one
    /// thread must be invisible to another: `exports` is a NaN-boxed pointer
    /// into the publishing thread's arena, and only that thread's scanner
    /// rewrites it. This is what lets one process host several Perry apps.
    #[test]
    fn path_registry_is_per_heap_not_per_process() {
        const KEY: &str = "/per-heap-isolation-fixture.js";
        MODULE_PATH_REGISTRY.with(|registry| {
            assert!(registry.register_final_exports(KEY.into(), 0xD1));
            assert_eq!(registry.published_exports(KEY), Some(0xD1));
        });

        let seen_by_second_heap = std::thread::spawn(|| {
            MODULE_PATH_REGISTRY.with(|registry| registry.published_exports(KEY))
        })
        .join()
        .unwrap();
        assert_eq!(
            seen_by_second_heap, None,
            "a second heap must not observe the first heap's exports pointer"
        );

        // The publishing thread still sees its own entry: isolation, not loss.
        MODULE_PATH_REGISTRY.with(|registry| {
            assert_eq!(registry.published_exports(KEY), Some(0xD1));
            registry.remove_for_test(KEY);
        });
    }

    /// A worker runs its entry's `__init`, never `perry_module_init`, so it
    /// registers no initializers itself. Without the spawner's table a
    /// Deferred module is a miss on the worker; with it, the worker runs the
    /// initializer on its own heap.
    #[test]
    fn worker_adopts_the_spawning_threads_initializers() {
        const KEY: &str = "/worker-deferred-path.js";
        static ROWS: [PathModuleRow; 1] = [PathModuleRow::new(KEY, 0x3000)];
        MODULE_PATH_REGISTRY.with(|registry| registry.register_table(&ROWS));
        let image = current_path_init_image();
        let (without, with) = std::thread::spawn(move || {
            let without = MODULE_PATH_REGISTRY
                .with(|registry| registry.require_with(KEY, &|_addr| unreachable!()));
            adopt_path_init_image(image);
            let with = MODULE_PATH_REGISTRY.with(|registry| {
                let ran = std::cell::Cell::new(0usize);
                let outcome = registry.require_with(KEY, &|addr| {
                    ran.set(addr);
                    assert!(registry.register_final_exports(KEY.into(), 0xC3));
                    Ok(())
                });
                assert_eq!(ran.get(), 0x3000, "the spawner's initializer must run here");
                outcome
            });
            (without, with)
        })
        .join()
        .unwrap();
        assert_eq!(without, Ok(None), "a thread with no table must miss");
        assert_eq!(with, Ok(Some(0xC3)));
    }

    /// The Coop shape: many apps in one process load the SAME module path.
    /// Each heap must run its own initializer and get its own exports, with
    /// no thread refused and no initializer skipped as already-done.
    #[test]
    fn every_heap_runs_its_own_initializer_for_the_same_path() {
        const KEY: &str = "/shared-bundle-path.js";
        static ROWS: [PathModuleRow; 1] = [PathModuleRow::new(KEY, 0x2000)];
        fn init_on_this_heap(marker: u64) -> Option<u64> {
            // Registers only the program TABLE, never a record, so the
            // require below has to make this heap's record from the row: the
            // path a second heap actually takes. Every heap registers the
            // program's table as its `perry_module_init` runs.
            MODULE_PATH_REGISTRY.with(|registry| registry.register_table(&ROWS));
            MODULE_PATH_REGISTRY.with(|registry| {
                let ran = std::cell::Cell::new(false);
                let outcome = registry.require_with(KEY, &|_addr| {
                    ran.set(true);
                    assert!(registry.register_final_exports(KEY.into(), marker));
                    Ok(())
                });
                assert!(ran.get(), "this heap's initializer must actually run");
                outcome.expect("no heap may be refused ownership")
            })
        }

        let first = init_on_this_heap(0xA1);
        let second = std::thread::spawn(|| init_on_this_heap(0xB2))
            .join()
            .unwrap();

        assert_eq!(first, Some(0xA1));
        assert_eq!(
            second,
            Some(0xB2),
            "the second heap got the first heap's value"
        );
        MODULE_PATH_REGISTRY.with(|registry| registry.remove_for_test(KEY));
    }

    #[test]
    fn resolution_presence_includes_uninitialized_and_failed_modules() {
        let registry = PathModuleRegistry::default();
        let key = "resolve-only.js";
        static ROWS: [PathModuleRow; 1] = [PathModuleRow::new("resolve-only.js", 23)];
        assert!(!registry.contains_registered(key));
        registry.register_table(&ROWS);
        assert!(registry.contains_registered(key));
        assert_eq!(registry.published_exports(key), None);
        assert_eq!(
            registry.require_with(key, &|_| Err(caught(TAG_UNDEFINED))),
            Err(PathModuleRequireError::Initializer(caught(TAG_UNDEFINED)))
        );
        assert!(registry.contains_registered(key));
        registry.remove_for_test(key);
        assert!(
            registry.contains_registered(key),
            "the table row is sufficient"
        );
    }

    #[test]
    fn undefined_export_is_present_and_distinct_from_a_miss() {
        let registry = PathModuleRegistry::default();
        assert!(registry.register_init("undefined.js".into(), 13));
        let value = registry
            .require_with("undefined.js", &|_| {
                assert!(registry.register_partial("undefined.js".into(), TAG_UNDEFINED, None));
                assert!(registry.register_final_exports("undefined.js".into(), TAG_UNDEFINED));
                Ok(())
            })
            .unwrap();

        assert_eq!(value, Some(TAG_UNDEFINED));
        assert!(registry.has_exports("undefined.js"));
        assert_eq!(
            registry.require_with("missing.js", &|_| unreachable!()),
            Ok(None)
        );
    }

    #[test]
    fn concurrent_initialization_failure_is_shared_and_cached_without_retry() {
        const THREADS: usize = 20;
        let registry = Arc::new(PathModuleRegistry::default());
        assert!(registry.register_init("throws.js".into(), 17));
        let starts = Arc::new(Barrier::new(THREADS + 1));
        let init_entered = Arc::new(Barrier::new(2));
        let release_init = Arc::new(Barrier::new(2));
        let calls = Arc::new(AtomicUsize::new(0));
        let error = caught(0x7FFD_0000_0000_0042);

        let mut workers = Vec::new();
        for _ in 0..THREADS {
            let registry = Arc::clone(&registry);
            let starts = Arc::clone(&starts);
            let init_entered = Arc::clone(&init_entered);
            let release_init = Arc::clone(&release_init);
            let calls = Arc::clone(&calls);
            workers.push(std::thread::spawn(move || {
                starts.wait();
                registry.require_with("throws.js", &|addr| {
                    assert_eq!(addr, 17);
                    calls.fetch_add(1, Ordering::Relaxed);
                    init_entered.wait();
                    release_init.wait();
                    Err(error)
                })
            }));
        }

        starts.wait();
        init_entered.wait();
        release_init.wait();
        for worker in workers {
            assert_eq!(
                worker.join().unwrap(),
                Err(PathModuleRequireError::Initializer(error))
            );
        }
        assert_eq!(
            registry.require_with("throws.js", &|_| {
                panic!("failed path modules use the explicit no-retry policy")
            }),
            Err(PathModuleRequireError::Initializer(error))
        );
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn canonical_alias_cannot_replace_the_first_initializer() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp = std::env::temp_dir().join(format!(
            "perry-path-module-alias-{}-{nonce}",
            std::process::id()
        ));
        let nested = temp.join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        let module = temp.join("module.js");
        std::fs::write(&module, "module.exports = 1;").unwrap();
        let direct = canonicalize_module_path(&module.to_string_lossy());
        let aliased =
            canonicalize_module_path(&nested.join("..").join("module.js").to_string_lossy());
        assert_eq!(direct, aliased);

        let registry = PathModuleRegistry::default();
        assert!(registry.register_init(direct.clone(), 19));
        assert!(!registry.register_init(aliased, 23));
        let seen = AtomicUsize::new(0);
        assert_eq!(
            registry.require_with(&direct, &|addr| {
                seen.store(addr, Ordering::Relaxed);
                assert!(registry.register_final_exports(direct.clone(), 0xC1));
                Ok(())
            }),
            Ok(Some(0xC1))
        );
        assert_eq!(seen.load(Ordering::Relaxed), 19);
        std::fs::remove_dir_all(temp).unwrap();
    }

    /// R-MODULE-INDEX: a program's table is found by binary search over its
    /// sorted path column; a row has no record until it is first used.
    #[test]
    fn table_rows_are_found_by_path_without_records() {
        static ROWS: [PathModuleRow; 3] = [
            PathModuleRow::new("/app/a.js", 61),
            PathModuleRow::new("/app/b.js", 67),
            PathModuleRow::new("/app/c/index.js", 71),
        ];
        let registry = PathModuleRegistry::default();
        registry.register_table(&ROWS);
        registry.register_table(&ROWS);
        assert_eq!(
            registry.lock().tables.len(),
            1,
            "one table, registered once"
        );
        for row in &ROWS {
            let key = std::str::from_utf8(row.path()).unwrap();
            assert!(registry.contains_registered(key), "{key}");
        }
        assert!(!registry.contains_registered("/app/aa.js"));
        assert!(!registry.contains_registered("/app"));
        assert!(
            registry.lock().records.is_empty(),
            "registration makes no record"
        );
        let ran = AtomicUsize::new(0);
        assert_eq!(
            registry.require_with("/app/b.js", &|addr| {
                ran.store(addr, Ordering::Relaxed);
                assert!(registry.register_final_exports("/app/b.js".into(), 0xB7));
                Ok(())
            }),
            Ok(Some(0xB7))
        );
        assert_eq!(ran.load(Ordering::Relaxed), 67);
        let state = registry.lock();
        assert_eq!(state.records.len(), 1);
        assert!(state.named.is_empty(), "a table module is never named");
    }

    /// A second initializer for a path the table holds is an alias: rejected.
    #[test]
    fn alias_of_a_table_row_is_rejected() {
        static ROWS: [PathModuleRow; 1] = [PathModuleRow::new("/app/one.js", 73)];
        let registry = PathModuleRegistry::default();
        registry.register_table(&ROWS);
        assert!(registry.register_init("/app/one.js".into(), 73));
        assert!(!registry.register_init("/app/one.js".into(), 79));
        assert!(registry.lock().named.is_empty());
    }

    /// Rows baked under the install-root mark sort last and are named by the
    /// path with the program's install root spelled out.
    #[test]
    fn marked_table_rows_are_found_under_the_install_root() {
        const MARKED: &str = "\u{FDD0}perry:@entry/lib/m.js";
        assert!(MARKED.starts_with(crate::install_root::INSTALL_ROOT_MARK));
        static ROWS: [PathModuleRow; 2] = [
            PathModuleRow::new("/abs/x.js", 83),
            PathModuleRow::new(MARKED, 89),
        ];
        let registry = PathModuleRegistry::default();
        registry.register_table(&ROWS);
        // Spelled as a canonical path: Windows has another separator.
        let root = crate::install_root::install_root(ROWS.as_ptr().cast());
        let key = std::path::Path::new(root).join("lib").join("m.js");
        let key = key.to_str().unwrap().to_string();
        assert!(registry.contains_registered(&key));
        assert!(!registry.contains_registered(
            MARKED.trim_start_matches(crate::install_root::INSTALL_ROOT_MARK)
        ));
        assert_eq!(registry.lock().tables[0].key(1), key);
        assert_eq!(
            registry.require_with(&key, &|addr| {
                assert_eq!(addr, 89);
                Ok(())
            }),
            Ok(None)
        );
    }
}
