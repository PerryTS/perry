//! Finished objects of LLVM units, addressed by what decides their bytes.
//!
//! The driver's object cache is keyed on a module's inputs (HIR, options, whole-program facts), so an
//! edit elsewhere can change a module's key without changing the IR it lowers to. This store is asked
//! after lowering and before LLVM: an entry's name is a SHA-256 over the unit's final IR, the plan
//! arguments, the target, the root backend, the program state the backend reads, and the driver's
//! [identity](UnitStore::open) (compiler build, tools, `PERRY_*` switches). The same name therefore means
//! the same object, whichever module, build or project state asked for it.
//!
//! Entries are written as units finish, so an interrupted module also resumes from them.

use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::hash::Hasher;
use std::io::Write;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use anyhow::{Result, bail};

/// The most one target's store keeps on disk after a build ([`UnitStore::trim`]),
/// unless `PERRY_UNIT_CACHE_MAX_MB` says otherwise.
const MAX_STORE_BYTES: u64 = 2 << 30;

const MAGIC: &[u8; 8] = b"PERRYUC2";
const HEADER: usize = MAGIC.len() + 16;

thread_local! {
    static CURRENT: RefCell<Option<UnitStore>> = const { RefCell::new(None) };
}

/// `PERRY_CHECK_UNIT_CACHE=1`, a diagnostic: every unit is compiled although
/// the store has it, and an object that differs from its entry fails the build.
pub fn check_requested() -> bool {
    std::env::var("PERRY_CHECK_UNIT_CACHE").as_deref() == Ok("1")
}

fn max_store_bytes(megabytes: Option<&str>) -> u64 {
    megabytes
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map_or(MAX_STORE_BYTES, |value| value.saturating_mul(1 << 20))
}

/// These write their files while LLVM runs, so a reused object would leave
/// them empty.
fn dumps_requested() -> bool {
    std::env::var_os("PERRY_LLVM_KEEP_IR").is_some() || std::env::var_os("PERRY_SAVE_LL").is_some()
}

struct Shared {
    directory: PathBuf,
    identity: String,
    check: bool,
    reuse: bool,
    /// Entries are written.
    keep: bool,
    reused: AtomicUsize,
    compiled: AtomicUsize,
    stored: AtomicUsize,
}

/// One build's handle on the store, cloned into every codegen worker.
#[derive(Clone)]
pub struct UnitStore {
    shared: Arc<Shared>,
    /// The module (or link-stage product) a check failure names.
    owner: Arc<str>,
    /// The entries asked for through this handle and its clones.
    units: Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
}

/// Restores the thread's previous store when dropped.
pub struct StoreScope {
    previous: Option<UnitStore>,
    _this_thread: PhantomData<*const ()>,
}

impl Drop for StoreScope {
    fn drop(&mut self) {
        CURRENT.with(|current| current.replace(self.previous.take()));
    }
}

/// Make `store` the calling thread's store; `None` disables it, inside an
/// outer scope too. Unit workers get an owned clone from their producer.
pub fn enter(store: Option<UnitStore>) -> StoreScope {
    StoreScope {
        previous: CURRENT.with(|current| current.replace(store)),
        _this_thread: PhantomData,
    }
}

pub(crate) fn current() -> Option<UnitStore> {
    CURRENT.with(|current| current.borrow().clone())
}

impl UnitStore {
    /// The store at `<cache_dir>/ir-objects/<target>`. `identity` must name everything outside the unit
    /// that decides emitted bytes and that this crate does not know: the compiler build, external tools
    /// and every environment switch the compiler reads.
    pub fn open(cache_dir: &Path, target: &str, identity: String) -> Self {
        let check = check_requested();
        Self::with_policy(
            cache_dir.join("ir-objects").join(target),
            identity,
            check,
            !check && !dumps_requested(),
        )
    }

    /// A store that keeps no object and has none: it names the units of a
    /// build, for a comparison with another build's.
    pub fn naming(identity: String) -> Self {
        Self {
            shared: Arc::new(Shared {
                directory: PathBuf::new(),
                identity,
                check: false,
                reuse: false,
                keep: false,
                reused: AtomicUsize::new(0),
                compiled: AtomicUsize::new(0),
                stored: AtomicUsize::new(0),
            }),
            owner: Arc::from("program"),
            units: Default::default(),
        }
    }

    fn with_policy(directory: PathBuf, identity: String, check: bool, reuse: bool) -> Self {
        Self {
            shared: Arc::new(Shared {
                directory,
                identity,
                check,
                reuse,
                keep: true,
                reused: AtomicUsize::new(0),
                compiled: AtomicUsize::new(0),
                stored: AtomicUsize::new(0),
            }),
            owner: Arc::from("program"),
            units: Default::default(),
        }
    }

    /// The same store, naming `owner` in check failures.
    pub fn for_module(&self, owner: &str) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
            owner: Arc::from(owner),
            units: Default::default(),
        }
    }

    /// The input hashes of the units compiled or reused through this handle.
    pub fn units(&self) -> Vec<String> {
        let units = self.units.lock().unwrap_or_else(|e| e.into_inner());
        units.iter().cloned().collect()
    }

    /// `(reused, compiled)` units so far.
    pub fn counts(&self) -> (usize, usize) {
        (
            self.shared.reused.load(Ordering::Relaxed),
            self.shared.compiled.load(Ordering::Relaxed),
        )
    }

    /// Start the key of one unit with everything but its IR. `args` must not hold paths of this process.
    pub(crate) fn key<'a>(
        &self,
        target: &str,
        args: impl IntoIterator<Item = &'a str>,
        native_roots: bool,
    ) -> UnitKey {
        let mut key = UnitKey(Sha256::new());
        key.field(self.shared.identity.as_bytes());
        // The state the driver sets for the whole program and the backend reads.
        key.field(crate::function_order::program_function_layout_key().as_bytes());
        key.field(&[
            u8::from(crate::function::program_proper_tail_calls()),
            u8::from(native_roots),
        ]);
        key.field(target.as_bytes());
        let args: Vec<&str> = args.into_iter().collect();
        key.field(&(args.len() as u64).to_le_bytes());
        for arg in args {
            key.field(arg.as_bytes());
        }
        key
    }

    /// The entry of a result that is not a unit's object, under this store's
    /// bound. `input` must decide the result together with the identity.
    pub fn result(&self, kind: &str, input: &[u8]) -> UnitEntry {
        let mut key = UnitKey(Sha256::new());
        for field in [self.shared.identity.as_bytes(), kind.as_bytes(), input] {
            key.field(field);
        }
        self.entry(key)
    }

    pub(crate) fn entry(&self, key: UnitKey) -> UnitEntry {
        let name: String = key
            .0
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        self.units
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name.clone());
        UnitEntry {
            path: self.shared.directory.join(name),
            store: self.clone(),
        }
    }

    /// Delete the least recently used entries once the store outgrows its
    /// bound. For the end of codegen: a build that stored nothing costs nothing.
    pub fn trim(&self) {
        if self.shared.stored.load(Ordering::Relaxed) > 0 {
            let max = std::env::var("PERRY_UNIT_CACHE_MAX_MB").ok();
            trim_directory(&self.shared.directory, max_store_bytes(max.as_deref()));
        }
    }
}

/// Down to three quarters of `max`, so that a store at its bound is not
/// trimmed by every build.
fn trim_directory(directory: &Path, max: u64) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    let mut files: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let meta = entry.metadata().ok().filter(|meta| meta.is_file())?;
            Some((meta.modified().ok()?, meta.len(), entry.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|(_, length, _)| length).sum();
    if total <= max {
        return;
    }
    files.sort();
    for (_, length, path) in files {
        if total <= max / 4 * 3 {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= length;
        }
    }
}

/// The hash of one unit's input. Every field carries its length, so no two
/// field sequences feed the same bytes.
pub(crate) struct UnitKey(Sha256);

impl UnitKey {
    pub(crate) fn field(&mut self, bytes: &[u8]) {
        self.0.update((bytes.len() as u64).to_le_bytes());
        self.0.update(bytes);
    }
}

fn checksum(bytes: &[u8]) -> u64 {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    hash.write(bytes);
    hash.finish()
}

/// Where one unit's object is, or will be.
pub struct UnitEntry {
    path: PathBuf,
    store: UnitStore,
}

impl UnitEntry {
    /// The stored object, unless this build must run LLVM anyway.
    pub fn reuse(&self) -> Option<Vec<u8>> {
        if !self.store.shared.reuse {
            return None;
        }
        let object = self.load()?;
        self.store.shared.reused.fetch_add(1, Ordering::Relaxed);
        // `trim_directory` goes by modification time.
        if let Ok(file) = std::fs::OpenOptions::new().write(true).open(&self.path) {
            let _ = file.set_modified(std::time::SystemTime::now());
        }
        Some(object)
    }

    /// Truncation and corruption are misses.
    fn load(&self) -> Option<Vec<u8>> {
        let mut bytes = std::fs::read(&self.path).ok()?;
        if bytes.len() <= HEADER || &bytes[..8] != MAGIC {
            return None;
        }
        let length = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
        let digest = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
        if length != (bytes.len() - HEADER) as u64 || checksum(&bytes[HEADER..]) != digest {
            return None;
        }
        bytes.drain(..HEADER);
        Some(bytes)
    }

    /// Record the object LLVM just produced for this input. In check mode an
    /// entry that holds other bytes is an error naming `unit`.
    pub fn publish(&self, unit: &str, object: &[u8]) -> Result<()> {
        let shared = &self.store.shared;
        shared.compiled.fetch_add(1, Ordering::Relaxed);
        // Such an object points at files that this build deletes.
        if !shared.keep || object.is_empty() || crate::debug_units::names_retained_unit(object) {
            return Ok(());
        }
        if shared.check {
            if let Some(stored) = self.load() {
                if stored == object {
                    return Ok(());
                }
                let at = stored
                    .iter()
                    .zip(object)
                    .position(|(a, b)| a != b)
                    .unwrap_or_else(|| stored.len().min(object.len()));
                let other = self.path.with_extension("differs.o");
                let _ = std::fs::write(&other, object);
                bail!(
                    "PERRY_CHECK_UNIT_CACHE: {}, unit {unit}: the same LLVM input gave another object \
                     ({} bytes stored, {} bytes now, first difference at {at}). Stored: {} (after a \
                     {HEADER}-byte header), now: {}",
                    self.store.owner,
                    stored.len(),
                    object.len(),
                    self.path.display(),
                    other.display()
                );
            }
        }
        self.write(object);
        Ok(())
    }

    /// Best effort: a full or read-only disk must not change a compile. The
    /// rename publishes whole entries only, also between concurrent builds.
    fn write(&self, object: &[u8]) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let directory = &self.store.shared.directory;
        if std::fs::create_dir_all(directory).is_err() {
            return;
        }
        let temporary = directory.join(format!(
            ".unit-{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .and_then(|mut file| {
                file.write_all(MAGIC)?;
                file.write_all(&(object.len() as u64).to_le_bytes())?;
                file.write_all(&checksum(object).to_le_bytes())?;
                file.write_all(object)
            })
            .and_then(|()| std::fs::rename(&temporary, &self.path));
        match written {
            Ok(()) => {
                self.store.shared.stored.fetch_add(1, Ordering::Relaxed);
            }
            Err(_) => {
                let _ = std::fs::remove_file(&temporary);
            }
        }
    }
}

#[cfg(test)]
#[path = "unit_cache/tests.rs"]
mod tests;
