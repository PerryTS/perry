//! The whole-program analysis of an earlier build, taken over.
//!
//! The analysis is a function of the modules, its settings, the compiler and
//! the environment. [`KeptAnalysis`] names a result by a SHA-256 of all of
//! them, in the store that holds the finished LLVM units: it has that store's
//! size limit, checksum and atomic writes. Source positions are part of the
//! name, because the facts name their sites by position: an edit that moves
//! code analyses again. What the analysis asked the disk is in the result, and
//! `from_bytes` asks again.
//!
//! Where it is not certain that the name covers everything, nothing is read
//! and nothing is written ([`KeptAnalysis::open`]). `PERRY_CHECK_UNIT_CACHE=1`
//! analyses in any case and fails the build when the kept result is another.

use anyhow::Result;
use perry_codegen::unit_cache::{UnitEntry, UnitStore};
use perry_hir::stable_hash::{StableHasher, hash_module_with};
use perry_wpfacts::{Activation, FactsConfig};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::path::Path;

use super::compile_env::COMPILE_ENV_VARS;

pub(super) struct KeptAnalysis {
    store: UnitStore,
    entry: UnitEntry,
}

impl KeptAnalysis {
    /// The entry of one `pass` over `modules`. `None`: caches are off, this is
    /// a diagnostic run, the compiler cannot be told from another one, or an
    /// input has no stable text.
    pub(super) fn open(
        pass: &str,
        cache_dir: &Path,
        target: Option<&str>,
        modules: &[(String, &perry_hir::Module)],
        cfg: &FactsConfig,
        given: Option<&Activation>,
    ) -> Option<Self> {
        if super::debug_facts_budget::always_attempts()
            || perry_codegen::fallback_diag::enabled()
            || perry_hir::compile_settings::get().lists_unknown_values()
            || cfg.host.is_some()
            || std::env::var_os("PERRY_OBJECT_CACHE_BUILD_ID").is_some()
            || std::env::vars_os().any(|(name, _)| name.to_str().is_some_and(is_diagnostic))
        {
            return None;
        }
        let given = match given {
            Some(activation) => Some(activation.to_bytes()?),
            None => None,
        };
        let identity = super::object_cache::unit_store_identity(env!("CARGO_PKG_VERSION"))?;
        let store = UnitStore::open(cache_dir, target.unwrap_or("host"), identity);
        let entry = store.result(pass, &input(modules, cfg, given.as_deref()));
        Some(Self { store, entry })
    }

    pub(super) fn load(&self) -> Option<Vec<u8>> {
        self.entry.reuse()
    }

    pub(super) fn keep(&self, bytes: &[u8]) -> Result<()> {
        self.entry.publish("the whole-program analysis", bytes)?;
        self.store.trim();
        Ok(())
    }
}

/// A variable that makes the analysis print, trace or check, which a result
/// taken over would not do.
fn is_diagnostic(name: &str) -> bool {
    name.starts_with("PERRY_")
        && (name.ends_with("_DIAG")
            || !COMPILE_ENV_VARS.contains(&name)
                && (["PERRY_FACTS_", "PERRY_WPF_", "PERRY_TOPSTOP_"]
                    .iter()
                    .any(|prefix| name.starts_with(prefix))
                    || matches!(
                        name,
                        "PERRY_BLAST"
                            | "PERRY_HIRPOS_SAMPLE"
                            | "PERRY_K3_CENSUS"
                            | "PERRY_LIFE_CENSUS"
                            | "PERRY_VALUE_RECORDS_TRACE"
                    )))
}

fn field(h: &mut Sha256, bytes: &[u8]) {
    h.update((bytes.len() as u64).to_le_bytes());
    h.update(bytes);
}

/// The hash of what the analysis is given.
fn input(
    modules: &[(String, &perry_hir::Module)],
    cfg: &FactsConfig,
    given: Option<&[u8]>,
) -> [u8; 32] {
    let mut h = Sha256::new();
    let settings = FactsConfig {
        // Where the caller stops and watches the analysis.
        stop: None,
        progress: None,
        // Only the traces read the wrapped texts.
        wrap_sources: Default::default(),
        // A hash map, so its text has no fixed order.
        export_sources: Default::default(),
        ..cfg.clone()
    };
    field(&mut h, format!("{settings:?}").as_bytes());
    let mut sources: Vec<_> = cfg
        .export_sources
        .iter()
        .flat_map(|(module, of)| of.iter().map(move |(from, to)| (module, from, to)))
        .collect();
    sources.sort_unstable();
    field(&mut h, format!("{sources:?}").as_bytes());
    field(&mut h, &[u8::from(given.is_some())]);
    field(&mut h, given.unwrap_or_default());
    let mut hashes: Vec<_> = modules
        .par_iter()
        .map(|(path, module)| (path, module_hash(module)))
        .collect();
    hashes.sort_unstable();
    for (path, hash) in hashes {
        field(&mut h, path.as_bytes());
        field(&mut h, &hash);
    }
    h.finalize().into()
}

/// Everything the serialization of a module holds, its positions included.
fn module_hash(module: &perry_hir::Module) -> [u8; 32] {
    struct Content(Sha256);
    impl StableHasher for Content {
        fn write(&mut self, bytes: &[u8]) {
            self.0.update(bytes);
        }
        fn finish(&self) -> u64 {
            0
        }
        fn position(&mut self, at: u32) {
            self.0.update(at.to_le_bytes());
        }
    }
    let mut content = Content(Sha256::new());
    hash_module_with(module, &mut content);
    content.0.finalize().into()
}

#[cfg(test)]
#[path = "analysis_cache_tests.rs"]
mod tests;
