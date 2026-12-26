//! Object cache entries by what the module was told.
//!
//! The object key holds the module's own inputs. What it read of the
//! whole-program stores is in the entry: the questions its lowering asked and
//! the hashes of the answers (`perry_codegen::read_log`). `<key>.reads` keeps
//! the most recently used entries of a key, newest first; the entry whose questions
//! all get the same answers in this build names the object to reuse.

use super::*;
use perry_codegen::read_log::{changed_read, Query};

/// Entries kept per key: going back to an earlier state of another module
/// finds this module's earlier object.
const KEPT: usize = 4;

/// `PERRY_CHECK_KEY_SLICE=1`: lower every module whose cached object could be
/// reused and fail when its LLVM units or its questions differ from the entry's.
pub fn check_key_slice() -> bool {
    static CHECK: OnceLock<bool> = OnceLock::new();
    *CHECK.get_or_init(|| std::env::var("PERRY_CHECK_KEY_SLICE").as_deref() == Ok("1"))
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ToldEntry {
    /// The key of the entry's object and sidecars.
    pub key: u64,
    /// The input hashes of the module's LLVM units (empty without a store).
    units: Vec<String>,
    reads: Vec<(Query, u64)>,
}

impl ToldEntry {
    pub fn new(module_key: u64, units: Vec<String>, reads: Vec<(Query, u64)>) -> Self {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        (module_key, &reads).hash(&mut hasher);
        Self {
            key: hasher.finish(),
            units,
            reads,
        }
    }

    pub fn units(&self) -> &[String] {
        &self.units
    }

    /// Check mode: `fresh` was just lowered although every question of this
    /// entry has the same answer, so it must hand LLVM the same units.
    pub fn check(
        &self,
        fresh: &Self,
        path: &Path,
        object: &[u8],
        module: &str,
    ) -> Result<(), String> {
        let same = if self.units.is_empty() || fresh.units.is_empty() {
            fs::read(path).is_ok_and(|stored| stored == object)
        } else {
            self.units == fresh.units
        };
        if same && self.reads == fresh.reads {
            return Ok(());
        }
        if same {
            let differs = |of: &Self, other: &Self| {
                let read = of.reads.iter().find(|read| !other.reads.contains(read));
                read.map(|(query, _)| format!("{query:?}"))
            };
            return Err(format!(
                "PERRY_CHECK_KEY_SLICE: module '{module}' asks other questions than its entry holds, although every answer it noted is unchanged (only the entry: {:?}; only this build: {:?})",
                differs(self, fresh),
                differs(fresh, self)
            ));
        }
        let unnoted = fresh
            .reads
            .iter()
            .find(|read| !self.reads.contains(read))
            .map_or("no question differs".to_string(), |(query, _)| {
                format!("first question the entry does not hold: {query:?}")
            });
        Err(format!(
            "PERRY_CHECK_KEY_SLICE: module '{module}' lowers differently although every answer it noted is unchanged ({} questions; {unnoted})",
            self.reads.len()
        ))
    }
}

type CachedObject = (PathBuf, Vec<String>, Vec<(u32, perry_codegen::BirthShape)>);

impl ObjectCache {
    fn told_path_for(&self, key: u64) -> Option<PathBuf> {
        self.cache_dir
            .as_ref()
            .map(|d| d.join(format!("{key:016x}.reads")))
    }

    /// An unreadable file holds no entry: the module is a miss.
    fn told_entries(&self, key: u64) -> Vec<ToldEntry> {
        self.told_path_for(key)
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// The object of the entry of `key` whose questions `opts` and the
    /// installed stores answer as they did when it was compiled.
    pub fn lookup_told(
        &self,
        key: u64,
        opts: &perry_codegen::CompileOptions,
        places: &perry_hir::stable_hash::Places,
    ) -> Option<(ToldEntry, CachedObject)> {
        let mut changed = None;
        for (at, entry) in self.told_entries(key).into_iter().enumerate() {
            match changed_read(&entry.reads, opts, places) {
                None => {
                    let object = self.lookup_path_with_ffi(entry.key)?;
                    // The state in use is not the one to drop next.
                    if at > 0 {
                        self.remember(key, &entry);
                    }
                    return Some((entry, object));
                }
                Some(query) => {
                    changed.get_or_insert_with(|| format!("{query:?}"));
                }
            }
        }
        if let Some(query) = changed {
            if std::env::var("PERRY_DEV_VERBOSE").as_deref() == Ok("1") {
                eprintln!("  • cache entry not reusable: key={key:016x} other answer to {query}");
            }
        }
        self.misses.fetch_add(1, Ordering::Relaxed);
        None
    }

    /// Put `entry` first in the entries of `key`.
    pub fn remember(&self, key: u64, entry: &ToldEntry) {
        let Some(path) = self.told_path_for(key) else {
            return;
        };
        let mut entries = self.told_entries(key);
        entries.retain(|old| old.key != entry.key);
        entries.insert(0, entry.clone());
        entries.truncate(KEPT);
        if let Ok(text) = serde_json::to_string(&entries) {
            Self::store_sidecar(&path, &[&text]);
        }
    }
}
