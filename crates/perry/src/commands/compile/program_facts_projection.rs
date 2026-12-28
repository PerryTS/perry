use super::*;

pub(super) fn verification_sites(
    pf: &perry_wpfacts::ProgramFacts,
    path: Option<&str>,
) -> Vec<perry_codegen::verify_facts::SiteClaim> {
    use perry_codegen::verify_facts::{SiteClaim, SiteVerdict};
    pf.sites
        .iter()
        .enumerate()
        .filter_map(|(ordinal, site)| {
            if site.access.is_store() {
                return None;
            }
            let module = pf.module_paths.get(site.module as usize)?;
            if path.is_some_and(|path| path != module) {
                return None;
            }
            let verdict = match site.verdict {
                perry_wpfacts::Verdict::OwnLength => SiteVerdict::OwnLength,
                perry_wpfacts::Verdict::NativeMember => SiteVerdict::NativeMember,
                perry_wpfacts::Verdict::HostMember { .. }
                | perry_wpfacts::Verdict::HostGet { .. } => SiteVerdict::HostMember,
                perry_wpfacts::Verdict::T0Mono => SiteVerdict::T0Mono,
                perry_wpfacts::Verdict::T0Set => SiteVerdict::T0Set,
                perry_wpfacts::Verdict::E0 => SiteVerdict::E0,
                perry_wpfacts::Verdict::Dead => SiteVerdict::Dead,
                perry_wpfacts::Verdict::OwnDataOrAbsent => SiteVerdict::OwnDataOrAbsent,
                perry_wpfacts::Verdict::Throws => SiteVerdict::Throws,
                perry_wpfacts::Verdict::NsExport => SiteVerdict::NsExport,
                perry_wpfacts::Verdict::IntrinsicCall => SiteVerdict::IntrinsicCall,
                perry_wpfacts::Verdict::AccessorGet
                | perry_wpfacts::Verdict::AccessorSet
                | perry_wpfacts::Verdict::AddsKey
                | perry_wpfacts::Verdict::KnownObjectStore
                | perry_wpfacts::Verdict::HostSet { .. }
                | perry_wpfacts::Verdict::PerKind
                | perry_wpfacts::Verdict::ProxyTrap
                | perry_wpfacts::Verdict::No(_) => return None,
            };
            Some(SiteClaim {
                ordinal,
                module: module.clone(),
                byte_offset: site.byte_offset.checked_sub(1),
                key: site.key.clone(),
                is_call: site.is_call,
                bodies: site.bodies.clone(),
                verdict,
            })
        })
        .collect()
}

/// NXETAG1: the TRUNC-ONLY locals of module `path` (`perry_wpfacts`
/// `trunc_locals`): the facts describe the program in which each of their
/// writes is `| 0`, so the driver makes it that program
/// (`perry_hir::trunc_writes`) whenever the facts exist. The rewrite is exact
/// whether or not codegen reads the facts: in it every read of such a local
/// sees the same values.
pub(crate) fn trunc_locals(
    pf: &Option<Arc<perry_wpfacts::ProgramFacts>>,
    path: &Path,
) -> BTreeSet<u32> {
    let Some(pf) = pf else {
        return BTreeSet::new();
    };
    if pf.stats.aborted {
        return BTreeSet::new();
    }
    pf.bindings_for(&path.display().to_string())
        .map(|mb| mb.trunc_locals.iter().copied().collect())
        .unwrap_or_default()
}

/// The for-of loops of module `path` over a source annotated `Map` or `Set`
/// (source offsets) that walk the collection by index
/// (`perry_wpfacts` `collection_walks`). Empty under the same conditions as
/// [`namespace_pair_proven`].
pub(crate) fn index_walks(
    pf: &Option<Arc<perry_wpfacts::ProgramFacts>>,
    path: &Path,
) -> BTreeSet<u32> {
    let Some(pf) = pf else {
        return BTreeSet::new();
    };
    if !elide_enabled() || pf.stats.aborted {
        return BTreeSet::new();
    }
    pf.bindings_for(&path.display().to_string())
        .map(|mb| mb.collection_walks.iter().copied().collect())
        .unwrap_or_default()
}

/// Every import name the facts prove to be one `const` of another module is
/// read as that module's global (`perry_hir::imported_globals`).
pub(crate) fn link_imported_consts(
    pf: &Option<Arc<perry_wpfacts::ProgramFacts>>,
    modules: &mut perry_hir::ModuleMap,
) {
    let Some(pf) = pf else { return };
    if pf.stats.aborted || !elide_enabled() {
        return;
    }
    let paths: Vec<PathBuf> = modules.keys().cloned().collect();
    for path in paths {
        let Some(mb) = pf.bindings_for(&path.display().to_string()) else {
            continue;
        };
        let mut ids = std::collections::HashMap::new();
        let mut globals = Vec::new();
        for c in &mb.imported_consts {
            let Some(from) = modules.get(Path::new(&c.module)) else {
                continue;
            };
            let ty = from.init.iter().find_map(|s| match s {
                perry_hir::Stmt::Let { id, ty, .. } if *id == c.origin => Some(ty),
                _ => None,
            });
            let Some(ty) = ty else { continue };
            ids.insert(c.local.clone(), c.id);
            globals.push(perry_hir::imported_globals::ImportedGlobal {
                id: c.id,
                module: from.name.clone(),
                origin: c.origin,
                ty: perry_hir::imported_globals::portable_type(ty),
            });
        }
        let module = modules.get_mut(&path).expect("path is a key");
        if perry_hir::imported_globals::link_imports(module, &ids) > 0 {
            module.imported_globals = globals;
        }
    }
}

/// MATHC1: the namespace pair offsets of module `path` whose generic call is
/// proven to read the original builtin ([`perry_wpfacts::native_member_calls_of`]). Empty
/// without the facts, past their bounds, with the checks kept
/// (`PERRY_FACTS_ELIDE=0`): every pair is then its generic call. Interpreted
/// code writes no namespace member (INTERP PREMISE, owner 2026-11-29).
pub(crate) fn namespace_pair_proven(
    pf: &Option<Arc<perry_wpfacts::ProgramFacts>>,
    path: &Path,
) -> BTreeSet<u32> {
    let Some(pf) = pf else {
        return BTreeSet::new();
    };
    let key = path.display().to_string();
    if !elide_enabled() || pf.stats.aborted {
        return BTreeSet::new();
    }
    match pf.module_paths.iter().position(|p| *p == key) {
        Some(module) => perry_wpfacts::native_member_calls_of(pf, module, namespace_pairs_on()),
        None => BTreeSet::new(),
    }
}

/// MATHC5: the value calls of module `path` (call byte offset to member `m`)
/// whose callee the solve proves to be exactly the original `Math.<m>`
/// (`Verdict::IntrinsicCall`: the callee set is that one builtin function;
/// `IntrinsicCallee::Exact`: no source left a value out, no unknown code
/// holds the realm, no write reaches the member) and whose native the realm
/// declares `this = ignored` (its algorithm never reads `this`). Each such
/// call takes the intrinsic of `Math.<m>(args…)` (`namespace_pairs`). Empty
/// under the same conditions as [`namespace_pair_proven`].
pub(crate) fn alias_intrinsic_calls(
    pf: &Option<Arc<perry_wpfacts::ProgramFacts>>,
    path: &Path,
) -> BTreeMap<u32, String> {
    use perry_wpfacts::derive::IntrinsicCallee;
    let Some(pf) = pf else {
        return BTreeMap::new();
    };
    if !elide_enabled() || pf.stats.aborted {
        return BTreeMap::new();
    }
    let key = path.display().to_string();
    let Some(module) = pf.module_paths.iter().position(|p| *p == key) else {
        return BTreeMap::new();
    };
    let mut out: BTreeMap<u32, Option<String>> = BTreeMap::new();
    for s in pf
        .sites
        .iter()
        .filter(|s| s.module as usize == module && s.is_call && s.key == "()")
    {
        let member = match (&s.verdict, &s.intrinsic_callee) {
            (perry_wpfacts::Verdict::IntrinsicCall, Some(IntrinsicCallee::Exact(name)))
                if perry_wpfacts::native_effects::this_ignored(name) =>
            {
                name.strip_prefix("Math.").map(str::to_owned)
            }
            _ => None,
        };
        // Every site at the offset must agree (a site per function copy).
        let slot = out.entry(s.byte_offset).or_insert_with(|| member.clone());
        if *slot != member {
            *slot = None;
        }
    }
    out.into_iter().filter_map(|(o, m)| Some((o, m?))).collect()
}

/// MATHC3: the function ids of module `path` whose bodies the program never
/// runs (`BodyReach::inactive`: the solve completed, activation classified
/// the body and no path reaches it; the predicate the dead-body removal
/// reads). A namespace pair in one takes its intrinsic arm, the HIR a build
/// without the pair has. Empty under the same conditions as
/// [`namespace_pair_proven`] and when reach is incomplete.
pub(crate) fn namespace_pair_inactive(
    pf: &Option<Arc<perry_wpfacts::ProgramFacts>>,
    path: &Path,
) -> BTreeSet<u32> {
    let Some(pf) = pf else {
        return BTreeSet::new();
    };
    if !elide_enabled() || pf.stats.aborted {
        return BTreeSet::new();
    }
    let key = path.display().to_string();
    let reach = &pf.body_reach;
    reach
        .seen
        .iter()
        .filter(|b| b.0 == key && b.1 != u32::MAX && b.2.is_empty() && reach.inactive(b))
        .map(|b| b.1)
        .collect()
}

/// MATHC1: with the whole-program facts on every
/// direct builtin namespace call is lowered as the pair whose one arm the
/// call site's verdict picks; `PERRY_NS_PAIRS=0` keeps the old lowering.
/// GUARDS3: per class id, what a program write may give its instances or
/// its prototype (wpfacts `shadow_writes`), for codegen's prototype-census
/// binding sites: a chain none of them reaches needs no shadow-bit test.
/// `None` (every site keeps its tests) without whole-program facts or
/// with elision off. `PERRY_FACTS_SABOTAGE=
/// shadow-unwritten` claims every class the solver saw unwritten.
pub(crate) fn shadow_writes(
    pf: Option<&perry_wpfacts::ProgramFacts>,
) -> Option<perry_codegen::ProgramShadowWrites> {
    let pf = pf?;
    if !elide_enabled() || pf.stats.aborted {
        return None;
    }
    if pf.sabotage.as_deref() == Some("shadow-unwritten") {
        return Some(perry_codegen::ProgramShadowWrites {
            classes: pf
                .shadow_writes
                .keys()
                .map(|&cid| (cid, Default::default()))
                .collect(),
            ..Default::default()
        });
    }
    let classes = pf
        .shadow_writes
        .iter()
        .map(|(&cid, w)| {
            let w = perry_codegen::ClassShadowWrites {
                inst_names: w.inst_names.clone(),
                inst_top: w.inst_top,
                inst_num: w.inst_num,
                inst_any: w.inst_any.clone(),
                proto_names: w.proto_names.clone(),
                proto_top: w.proto_top,
                proto_num: w.proto_num,
                proto_any: w.proto_any.clone(),
                proto_relinked: w.proto_relinked.clone(),
            };
            (cid, w)
        })
        .collect();
    Some(perry_codegen::ProgramShadowWrites {
        classes,
        top: pf.shadow_lists.top.clone(),
        num: pf.shadow_lists.num.clone(),
    })
}

/// GUARDS1 class 2: the program-wide array chain facts codegen's inline
/// element and method guards read (`perry_codegen::
/// set_program_array_chain_facts`): `.0` the default chain's index bit
/// needs no test (DEC 250 locks index adds and relinks of
/// `%Array.prototype%`/`%Object.prototype%`; a relinked array carries its own
/// `GC_ARRAY_CUSTOM_PROTO` bit, which stays tested), claimed for a
/// whole-program facts build; `.1` neither prototype is ever modified
/// (wpfacts `array_methods_written`; interpreted code writes neither), so the
/// `ARRAY_METHODS_MODIFIED` bit needs no test either.
/// `PERRY_FACTS_SABOTAGE=array-chain-unwritten` claims both.
pub(crate) fn array_chain_facts(pf: Option<&perry_wpfacts::ProgramFacts>) -> (bool, bool) {
    let Some(pf) = pf else {
        return (false, false);
    };
    if pf.sabotage.as_deref() == Some("array-chain-unwritten") {
        return (true, true);
    }
    let index = !pf.stats.aborted;
    // INTERP PREMISE (owner 2026-11-29): interpreted code modifies neither prototype.
    let methods = index && pf.array_methods_written.is_none();
    (index, methods)
}

pub(crate) fn namespace_pairs_on() -> bool {
    perry_wpfacts::enabled_from_env() && std::env::var("PERRY_NS_PAIRS").as_deref() != Ok("0")
}

/// The directories compiler-generated modules (the CommonJS support module,
/// script strings, native ESM namespaces) are written to: `<cache dir>/
/// synthetic-modules`, as given and canonical (the modules are keyed by their
/// canonical path).
pub(super) fn synthetic_module_dirs(cache_dir: &Path) -> Vec<Vec<u8>> {
    let dir = cache_dir.join("synthetic-modules");
    let mut dirs = Vec::new();
    if let Ok(canonical) = dir.canonicalize() {
        dirs.push(canonical);
    }
    dirs.push(dir);
    dirs.dedup();
    dirs.iter()
        .map(|d| d.to_string_lossy().into_owned().into_bytes())
        .collect()
}

/// A synthetic module's name is its file under the cache dir, so the same
/// program dumped from two cache dirs would differ in every line naming one.
/// The dump names it relative to the cache dir instead (the file name is a
/// hash of the entry, stable across cache dirs).
pub(super) fn stable_synthetic_paths(mut bytes: Vec<u8>, synthetic: &[Vec<u8>]) -> Vec<u8> {
    const STABLE: &[u8] = b"<cache-dir>/synthetic-modules";
    for dir in synthetic {
        if dir.is_empty() {
            continue;
        }
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i..].starts_with(dir) {
                out.extend_from_slice(STABLE);
                i += dir.len();
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        bytes = out;
    }
    bytes
}
