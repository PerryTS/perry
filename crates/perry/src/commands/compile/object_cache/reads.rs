//! Object cache entries by what the module was told.
//!
//! The object key holds the module's own inputs. What it read of the
//! whole-program stores is in the entry: the questions its lowering asked and
//! the hashes of the answers (`perry_codegen::read_log`). `<key>.reads` keeps
//! the most recently used entries of a key, newest first; the entry whose questions
//! all get the same answers in this build names the object to reuse.

use super::super::pass_results::{PassResult, PassResults};
use super::*;
use perry_codegen::read_log::{Query, changed_read};
use std::sync::Arc;

/// Entries kept per key: going back to an earlier state of another module
/// finds this module's earlier object.
const KEPT: usize = 4;

/// `PERRY_CHECK_KEY_SLICE=1`: lower every module whose cached object could be
/// reused and fail when its LLVM units or its questions differ from the entry's.
pub fn check_key_slice() -> bool {
    static CHECK: OnceLock<bool> = OnceLock::new();
    *CHECK.get_or_init(|| std::env::var("PERRY_CHECK_KEY_SLICE").as_deref() == Ok("1"))
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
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

/// The entries each module had in the build before, as their file held them.
/// Whether an entry's questions still have their answers, and whether its
/// object is there, is asked in every build.
pub(crate) type KeptEntries = PassResults<(u64, Option<FileState>), (), Vec<Arc<ToldEntry>>>;

/// What tells a file of entries apart from an earlier one of its name. Every
/// writer renames a new file into place, so none changes under its state.
///
/// Without an inode, two files of one length written within one tick of the
/// clock look the same. The entries of the earlier one still answer their
/// questions or are not used: the module is compiled again, never wrongly.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FileState {
    len: u64,
    modified: Option<std::time::SystemTime>,
    /// Device, inode and the time of the last change to it.
    #[cfg(unix)]
    node: (u64, u64, i64, i64),
}

impl FileState {
    /// `None` for a file that is not there.
    fn of(path: &Path) -> Option<Self> {
        let metadata = fs::metadata(path).ok()?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Some(Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            #[cfg(unix)]
            node: (
                metadata.dev(),
                metadata.ino(),
                metadata.ctime(),
                metadata.ctime_nsec(),
            ),
        })
    }
}

pub(in super::super) type CachedObject =
    (PathBuf, Vec<String>, Vec<(u32, perry_codegen::BirthShape)>);

impl ObjectCache {
    pub(super) fn told_path_for(&self, key: u64) -> Option<PathBuf> {
        self.cache_dir
            .as_ref()
            .map(|d| d.join(format!("{key:016x}.reads")))
    }

    /// An unreadable file holds no entry: the module is a miss.
    fn told_entries(&self, key: u64) -> Vec<Arc<ToldEntry>> {
        self.told_path_for(key)
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<Vec<ToldEntry>>(&bytes).ok())
            .map(|entries| entries.into_iter().map(Arc::new).collect())
            .unwrap_or_default()
    }

    /// [`Self::told_entries`], from `kept` where the file of `key` is the one
    /// the build before read for the module at `path`.
    pub(super) fn entries_of(
        &self,
        kept: Option<&KeptEntries>,
        path: &Path,
        key: u64,
    ) -> anyhow::Result<Vec<Arc<ToldEntry>>> {
        let Some((kept, file)) = kept.zip(self.told_path_for(key)) else {
            return Ok(self.told_entries(key));
        };
        // Before the read: a file renamed into place in between is another one
        // for the next build.
        let state = FileState::of(&file);
        kept.result(
            path,
            (key, state),
            |()| true,
            || {
                Ok(PassResult {
                    questions: (),
                    result: self.told_entries(key),
                })
            },
        )
    }

    /// The object of the entry of `key`, the key of the module at `path`,
    /// whose questions `opts` and the installed stores answer as they did when
    /// it was compiled.
    pub fn lookup_told(
        &self,
        kept: Option<&KeptEntries>,
        path: &Path,
        key: u64,
        opts: &perry_codegen::CompileOptions,
        places: &perry_hir::stable_hash::Places,
    ) -> anyhow::Result<Option<(Arc<ToldEntry>, CachedObject)>> {
        let mut changed = None;
        for (at, entry) in self.entries_of(kept, path, key)?.into_iter().enumerate() {
            match changed_read(&entry.reads, opts, places) {
                None => {
                    let Some(object) = self.lookup_path_with_ffi(entry.key) else {
                        return Ok(None);
                    };
                    // The state in use is not the one to drop next.
                    if at > 0 {
                        self.remember(key, &entry);
                    }
                    return Ok(Some((entry, object)));
                }
                Some(query) => {
                    changed.get_or_insert_with(|| format!("{query:?}"));
                }
            }
        }
        if let Some(query) = changed
            && std::env::var("PERRY_DEV_VERBOSE").as_deref() == Ok("1")
        {
            eprintln!("  • cache entry not reusable: key={key:016x} other answer to {query}");
        }
        self.misses.fetch_add(1, Ordering::Relaxed);
        Ok(None)
    }

    /// Put `entry` first in the entries of `key`.
    pub fn remember(&self, key: u64, entry: &ToldEntry) {
        let Some(path) = self.told_path_for(key) else {
            return;
        };
        let mut entries = self.told_entries(key);
        entries.retain(|old| old.key != entry.key);
        entries.insert(0, Arc::new(entry.clone()));
        entries.truncate(KEPT);
        let entries: Vec<&ToldEntry> = entries.iter().map(|entry| &**entry).collect();
        if let Ok(text) = serde_json::to_string(&entries) {
            Self::store_sidecar(&path, &[&text]);
        }
    }
}
