//! In-memory parse cache for `perry dev` rebuilds.
//!
//! Extracted from `compile.rs` (Tier 2.1 of the compiler-improvement
//! plan, v0.5.333). The cache key is the absolute file path; a
//! re-parse is skipped when the source bytes haven't changed since the
//! last call. Counters track hit / miss for diagnostics.
//!
//! An AST lives for one collection: its second walk lowers the ASTs the first
//! one parsed. A `perry dev` session keeps the records of the collection
//! instead ([`super::dev_session`]), and a module whose record is taken over is
//! not parsed. Only a session without records keeps the ASTs across rebuilds.

use anyhow::{Result, anyhow};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

/// Default eviction threshold (Tier 4.5, v0.5.335). A typical project
/// has under 100 active source files; 500 keeps everything resident
/// while preventing the unbounded growth a long-running `perry dev`
/// session could otherwise produce (e.g. accidentally walking
/// `node_modules` and parsing thousands of files once). Override at
/// construction time via [`ParseCache::with_capacity`] for atypical
/// projects.
pub const DEFAULT_PARSE_CACHE_CAPACITY: usize = 500;

pub struct ParseCache {
    pub(super) entries: HashMap<PathBuf, ParseCacheEntry>,
    /// Insertion-order queue — when `entries.len() >= max_entries`,
    /// the front (oldest insertion) is evicted before adding a new
    /// entry. FIFO not LRU strictly, but functionally equivalent for
    /// the perry-dev access pattern: a file's miss → re-insert puts it
    /// at the back, while files that haven't been touched stay at the
    /// front and get evicted first. Picking FIFO over LRU avoids a new
    /// `lru` crate dep and the per-hit re-ordering it would need.
    order: VecDeque<PathBuf>,
    max_entries: usize,
    retain_across_rebuilds: bool,
    hits: usize,
    misses: usize,
}

impl Default for ParseCache {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_PARSE_CACHE_CAPACITY)
    }
}

pub(super) struct ParseCacheEntry {
    pub(super) source: String,
    pub(super) module: swc_ecma_ast::Module,
    /// What the parser recovered from, one line each.
    warnings: Vec<String>,
}

impl ParseCache {
    /// A batch build reuses ASTs during metadata re-lowering, then releases
    /// them before the HIR and LLVM codegen graphs reach their peak.
    pub(super) fn for_batch() -> Self {
        Self {
            retain_across_rebuilds: false,
            ..Self::with_capacity(usize::MAX)
        }
    }

    /// The collection is over. With `recorded` the next one starts from this
    /// one's records and has no use for the ASTs.
    pub(super) fn finish_lowering(&mut self, recorded: bool) {
        if recorded || !self.retain_across_rebuilds {
            self.entries = HashMap::new();
            self.order = VecDeque::new();
        }
    }

    /// Create a cache that holds up to `max_entries` parsed modules
    /// before evicting the oldest insertion. Pass `usize::MAX` to
    /// disable eviction (matches the pre-Tier-4.5 unbounded behaviour).
    pub fn with_capacity(max_entries: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            max_entries,
            retain_across_rebuilds: true,
            hits: 0,
            misses: 0,
        }
    }

    /// Number of cache hits since creation (or since `reset_counters`).
    pub fn hits(&self) -> usize {
        self.hits
    }

    /// Number of cache misses (fresh parses) since creation.
    pub fn misses(&self) -> usize {
        self.misses
    }

    /// Reset hit/miss counters. Intended to be called between dev rebuilds
    /// so the counters reflect a single rebuild rather than cumulative.
    pub fn reset_counters(&mut self) {
        self.hits = 0;
        self.misses = 0;
    }
}

/// Parse `source` via the cache: return a borrowed `&Module` from the
/// cache, reusing the last entry if its source bytes match, else
/// reparsing.
pub(super) fn parse_cached<'a>(
    cache: &'a mut ParseCache,
    path: &Path,
    source: &str,
    filename: &str,
) -> Result<&'a swc_ecma_ast::Module> {
    let fresh = cache.entries.get(path).is_some_and(|e| e.source == source);
    if fresh {
        cache.hits += 1;
    } else {
        let mut warnings = Vec::new();
        let parsed = perry_parser::parse_typescript_with_warnings(source, filename, &mut warnings)
            .map_err(|e| anyhow!("Failed to parse {}: {}", path.display(), e))?;

        let path_buf = path.to_path_buf();
        // If the path already had an older entry with stale source,
        // don't double-count it in the order queue — replace in-place.
        let was_present = cache.entries.contains_key(&path_buf);

        // Tier 4.5 eviction: enforce the configured cap before
        // inserting a brand-new path. Same-path re-inserts (above) bypass
        // eviction since the entry count is unchanged.
        if !was_present
            && cache.entries.len() >= cache.max_entries
            && let Some(victim) = cache.order.pop_front()
        {
            cache.entries.remove(&victim);
        }
        if !was_present {
            cache.order.push_back(path_buf.clone());
        }
        cache.entries.insert(
            path_buf,
            ParseCacheEntry {
                source: source.to_string(),
                module: parsed,
                warnings,
            },
        );
        cache.misses += 1;
    }
    // The entry is guaranteed to exist at this point (we just inserted on miss).
    let entry = &cache.entries[path];
    if !entry.warnings.is_empty() {
        // Once a build, also where a later walk or build finds the AST here.
        perry_parser::reads::tell(perry_parser::reads::Line {
            text: entry.warnings.join("\n"),
            to_output: false,
            once: Some(format!("parse {}", path.display())),
            warning: None,
        });
    }
    Ok(&entry.module)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC_V1: &str = "export function greet(name: string): string { return `hi ${name}`; }\n";
    const SRC_V2: &str =
        "export function greet(name: string): string { return `hello ${name}`; }\n";

    #[test]
    fn batch_asts_are_reused_during_lowering_and_released_afterward() {
        let mut cache = ParseCache::for_batch();
        let path = PathBuf::from("/virtual/greet.ts");
        parse_cached(&mut cache, &path, SRC_V1, "greet.ts").unwrap();
        parse_cached(&mut cache, &path, SRC_V1, "greet.ts").unwrap();
        assert_eq!((cache.hits(), cache.misses()), (1, 1));
        cache.finish_lowering(false);
        assert!(cache.entries.is_empty());
        assert!(cache.order.is_empty());
        assert_eq!((cache.hits(), cache.misses()), (1, 1));
        parse_cached(&mut cache, &path, SRC_V1, "greet.ts").unwrap();
        assert_eq!((cache.hits(), cache.misses()), (1, 2));
    }

    #[test]
    fn dev_asts_survive_lowering_only_where_nothing_was_recorded() {
        for (recorded, counts) in [(false, (1, 1)), (true, (0, 2))] {
            let mut cache = ParseCache::default();
            let path = PathBuf::from("/virtual/greet.ts");
            parse_cached(&mut cache, &path, SRC_V1, "greet.ts").unwrap();
            cache.finish_lowering(recorded);
            assert_eq!(cache.entries.is_empty(), recorded);
            parse_cached(&mut cache, &path, SRC_V1, "greet.ts").unwrap();
            assert_eq!((cache.hits(), cache.misses()), counts);
        }
    }

    #[test]
    fn first_call_is_a_miss() {
        let mut cache = ParseCache::default();
        let path = PathBuf::from("/virtual/greet.ts");
        let _ = parse_cached(&mut cache, &path, SRC_V1, "greet.ts").unwrap();
        assert_eq!(cache.hits(), 0);
        assert_eq!(cache.misses(), 1);
        assert_eq!(cache.entries.len(), 1);
    }

    #[test]
    fn identical_source_is_a_hit() {
        let mut cache = ParseCache::default();
        let path = PathBuf::from("/virtual/greet.ts");
        let _ = parse_cached(&mut cache, &path, SRC_V1, "greet.ts").unwrap();
        let _ = parse_cached(&mut cache, &path, SRC_V1, "greet.ts").unwrap();
        assert_eq!(cache.hits(), 1);
        assert_eq!(cache.misses(), 1);
    }

    #[test]
    fn changed_source_is_a_miss_and_replaces_entry() {
        let mut cache = ParseCache::default();
        let path = PathBuf::from("/virtual/greet.ts");
        let _ = parse_cached(&mut cache, &path, SRC_V1, "greet.ts").unwrap();
        let _ = parse_cached(&mut cache, &path, SRC_V2, "greet.ts").unwrap();
        // Two misses, zero hits; cache still holds one entry (the new version).
        assert_eq!(cache.hits(), 0);
        assert_eq!(cache.misses(), 2);
        assert_eq!(cache.entries.len(), 1);
        assert_eq!(cache.entries[&path].source, SRC_V2);
    }

    #[test]
    fn reverting_to_previous_source_is_still_a_miss() {
        // The cache keeps only the last version, not history. Reverting to a
        // prior source counts as a miss — documented behaviour.
        let mut cache = ParseCache::default();
        let path = PathBuf::from("/virtual/greet.ts");
        let _ = parse_cached(&mut cache, &path, SRC_V1, "greet.ts").unwrap();
        let _ = parse_cached(&mut cache, &path, SRC_V2, "greet.ts").unwrap();
        let _ = parse_cached(&mut cache, &path, SRC_V1, "greet.ts").unwrap();
        assert_eq!(cache.hits(), 0);
        assert_eq!(cache.misses(), 3);
    }

    #[test]
    fn distinct_paths_are_independent() {
        let mut cache = ParseCache::default();
        let p_a = PathBuf::from("/virtual/a.ts");
        let p_b = PathBuf::from("/virtual/b.ts");
        let _ = parse_cached(&mut cache, &p_a, SRC_V1, "a.ts").unwrap();
        let _ = parse_cached(&mut cache, &p_b, SRC_V1, "b.ts").unwrap();
        let _ = parse_cached(&mut cache, &p_a, SRC_V1, "a.ts").unwrap();
        let _ = parse_cached(&mut cache, &p_b, SRC_V1, "b.ts").unwrap();
        assert_eq!(cache.hits(), 2);
        assert_eq!(cache.misses(), 2);
    }

    #[test]
    fn reset_counters_clears_hit_miss_but_keeps_entries() {
        let mut cache = ParseCache::default();
        let path = PathBuf::from("/virtual/greet.ts");
        let _ = parse_cached(&mut cache, &path, SRC_V1, "greet.ts").unwrap();
        let _ = parse_cached(&mut cache, &path, SRC_V1, "greet.ts").unwrap();
        assert_eq!(cache.hits(), 1);
        assert_eq!(cache.misses(), 1);
        cache.reset_counters();
        assert_eq!(cache.hits(), 0);
        assert_eq!(cache.misses(), 0);
        // Next lookup for the same source should be a hit, not a miss —
        // entries survive reset_counters.
        let _ = parse_cached(&mut cache, &path, SRC_V1, "greet.ts").unwrap();
        assert_eq!(cache.hits(), 1);
        assert_eq!(cache.misses(), 0);
    }

    #[test]
    fn hit_returns_equivalent_ast_to_fresh_parse() {
        // A cache hit must give us the same AST shape as reparsing from
        // scratch — this is the correctness invariant V2.1 relies on.
        let mut cache = ParseCache::default();
        let path = PathBuf::from("/virtual/greet.ts");
        let first = parse_cached(&mut cache, &path, SRC_V1, "greet.ts")
            .unwrap()
            .clone();
        let cached = parse_cached(&mut cache, &path, SRC_V1, "greet.ts")
            .unwrap()
            .clone();
        let fresh = perry_parser::parse_typescript(SRC_V1, "greet.ts").unwrap();
        assert_eq!(first.body.len(), fresh.body.len());
        assert_eq!(cached.body.len(), fresh.body.len());
    }

    #[test]
    fn eviction_caps_entries_at_max_capacity() {
        // Tier 4.5 invariant: the cache MUST evict the oldest insertion
        // when adding a new entry would exceed max_entries. Otherwise a
        // `perry dev` session that walks node_modules grows unbounded.
        let mut cache = ParseCache::with_capacity(3);
        for i in 0..6 {
            let path = PathBuf::from(format!("/virtual/file{}.ts", i));
            let _ = parse_cached(
                &mut cache,
                &path,
                &format!("export const x = {};", i),
                "f.ts",
            )
            .unwrap();
        }
        assert_eq!(cache.entries.len(), 3, "cap must hold");
        // Files 0-2 (oldest) should have been evicted; 3-5 should remain.
        assert!(
            !cache
                .entries
                .contains_key(&PathBuf::from("/virtual/file0.ts"))
        );
        assert!(
            !cache
                .entries
                .contains_key(&PathBuf::from("/virtual/file2.ts"))
        );
        assert!(
            cache
                .entries
                .contains_key(&PathBuf::from("/virtual/file3.ts"))
        );
        assert!(
            cache
                .entries
                .contains_key(&PathBuf::from("/virtual/file5.ts"))
        );
    }

    #[test]
    fn re_inserting_same_path_does_not_count_against_cap() {
        // Path A is touched many times — the cap should still allow B
        // and C as separate entries because re-inserts at A don't grow
        // the ordering queue.
        let mut cache = ParseCache::with_capacity(2);
        let p_a = PathBuf::from("/virtual/a.ts");
        let p_b = PathBuf::from("/virtual/b.ts");
        let p_c = PathBuf::from("/virtual/c.ts");
        let _ = parse_cached(&mut cache, &p_a, SRC_V1, "a.ts").unwrap();
        let _ = parse_cached(&mut cache, &p_a, SRC_V2, "a.ts").unwrap(); // re-insert
        let _ = parse_cached(&mut cache, &p_b, SRC_V1, "b.ts").unwrap();
        // Cap is 2; inserting C should evict A (oldest unique entry).
        let _ = parse_cached(&mut cache, &p_c, SRC_V1, "c.ts").unwrap();
        assert_eq!(cache.entries.len(), 2);
        assert!(!cache.entries.contains_key(&p_a));
        assert!(cache.entries.contains_key(&p_b));
        assert!(cache.entries.contains_key(&p_c));
    }

    #[test]
    fn parse_error_propagates_and_does_not_poison_cache() {
        let mut cache = ParseCache::default();
        let path = PathBuf::from("/virtual/bad.ts");
        let err = parse_cached(&mut cache, &path, "let x: number = ;", "bad.ts");
        assert!(err.is_err());
        // A later good parse at the same path still works and is a miss.
        let ok = parse_cached(&mut cache, &path, SRC_V1, "bad.ts");
        assert!(ok.is_ok());
        assert_eq!(cache.hits(), 0);
        assert_eq!(cache.misses(), 1);
    }
}
