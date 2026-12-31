use anyhow::Result;
use perry_parser::reads::{Answer, Ask, BuildLog, FileRead};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::compile_env::{COMPILE_ENV_VARS, compile_env_value};
use super::dev_session::verify_requested;
use super::link::{ByStamp, LinkInputState, LinkInputs, file_stamp, is_archive};

use super::{
    BuildCacheStats, CompilationContext, CompileArgs, CompileResult,
    optimized_libs::{
        gc_collector_diagnostics_requested, gc_diagnostics_requested, gc_instruments_requested,
        gc_trace_requested, hot_diag_requested,
    },
};

const BUILD_CACHE_MANIFEST_VERSION: u32 = 5;

#[derive(Debug)]
pub(super) struct BuildCacheProbe {
    args_key: String,
    manifest_path: PathBuf,
    cache_dir: PathBuf,
    output_path: PathBuf,
    target_name: String,
    input_path: PathBuf,
    project_root: PathBuf,
    cache_root: PathBuf,
    eligible: Result<(), String>,
    /// When the build started.
    started: SystemTime,
    /// What this build asks of the file system.
    asked: BuildLog,
}

/// What a finished build rests on beside the modules it was made of, and the
/// executable it left, for the next build of a session ([`super::kept_build`]).
#[derive(Debug)]
pub(super) struct RestOfBuild {
    manifest: BuildCacheManifest,
    /// The `sources` of the manifest that only the walks read. They compare
    /// them, by what became of them and not by their bytes.
    walked: BTreeSet<String>,
    /// What the link took; `None` until it is said.
    linked_with: Option<(LinkInputs, LinkInputState)>,
}

impl RestOfBuild {
    /// What the link of the build that `probe` began took; without it it is not
    /// known what the executable rests on.
    pub(super) fn linked_with(
        mut self,
        inputs: Option<&LinkInputs>,
        probe: &BuildCacheProbe,
    ) -> Result<Self, String> {
        let inputs = inputs.ok_or("link-inputs")?;
        let state = inputs.state().map_err(|_| "link-input-fingerprint")?;
        if inputs.changed_since(probe.started) {
            return Err("link-input-changed-during-build".to_string());
        }
        self.linked_with = Some((inputs.clone(), state));
        Ok(self)
    }

    /// Where `now`, a build of the same program, is another one.
    pub(super) fn first_difference(&self, now: &Self) -> Option<String> {
        let compared = |rest: &Self| {
            let mut manifest = rest.manifest.clone();
            // Asked again on their own, and not the same ones in every build:
            // the order of a map decides which module asks first.
            manifest.answers.clear();
            for source in &mut manifest.sources {
                if rest.walked.contains(&source.path) {
                    (source.size, source.sha256) = (0, "walked".to_string());
                }
            }
            manifest
        };
        let texts = |rest: &Self| {
            let text = format!("{:#?}\n{:#?}", compared(rest), rest.linked_with);
            text.lines().map(str::to_owned).collect::<Vec<_>>()
        };
        if compared(self) == compared(now)
            && self.walked == now.walked
            && self.linked_with == now.linked_with
        {
            return None;
        }
        let (kept, now) = (texts(self), texts(now));
        let at = kept.iter().zip(&now).take_while(|(a, b)| a == b).count();
        let part = |lines: &[String]| {
            let from = at.saturating_sub(2).min(lines.len());
            lines[from..]
                .iter()
                .take(4)
                .map(|line| line.trim())
                .collect::<Vec<_>>()
                .join(" ")
        };
        Some(format!("kept {}, now {}", part(&kept), part(&now)))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct BuildCacheManifest {
    version: u32,
    perry_version: String,
    perry_build_id: FileFingerprint,
    args_key: String,
    env: Vec<EnvFingerprint>,
    input_path: String,
    output_path: String,
    target: String,
    compiled_features: Vec<String>,
    sources: Vec<FileFingerprint>,
    config_inputs: Vec<FileFingerprint>,
    /// What the build asked of the file system and the answers it got, those
    /// that a path does not exist among them: a file that takes the place of
    /// another is not one of the files above. A text that one of these
    /// fingerprints covers is left out.
    answers: Vec<FileRead>,
    runtime_inputs: Vec<FileFingerprint>,
    object_fingerprints: Vec<String>,
    native_modules: usize,
    js_modules: usize,
    output: FileFingerprint,
    sidecar_outputs: Vec<FileFingerprint>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct FileFingerprint {
    path: String,
    size: u64,
    sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct EnvFingerprint {
    name: String,
    value: Option<String>,
}

/// What a link produced and what it was made from.
pub(super) struct FinishedLink<'a> {
    pub(super) output_path: &'a Path,
    pub(super) target: Option<&'a str>,
    pub(super) compiled_features: &'a [String],
    pub(super) object_fingerprints: &'a [String],
    pub(super) runtime_inputs: &'a [PathBuf],
    pub(super) keeps_debug_data: bool,
    pub(super) failed_modules: usize,
}

impl BuildCacheProbe {
    /// `cache_root` is the config root (where package.json lives) used to
    /// pick up config-file inputs; `cache_dir` is the already-resolved
    /// Perry cache directory the build manifest is written under.
    pub(super) fn new(
        args: &CompileArgs,
        project_root: &Path,
        cache_root: &Path,
        cache_dir: &Path,
        started: SystemTime,
        asked: BuildLog,
    ) -> Self {
        let output_path = default_output_path(args);
        let output_identity = absolute_identity(&output_path);
        let manifest_name = format!("{}.json", short_hash(output_identity.as_bytes()));
        let manifest_path = cache_dir
            .join("build")
            .join(args.target.as_deref().unwrap_or("native"))
            .join(manifest_name);
        // Embed patterns, package hooks, and resource directories are rooted at
        // the walked-up config root, not the entry file's parent directory.
        // Keep cache eligibility/keying aligned with run_pipeline's embed
        // resolution so `src/main.ts --embed ./dist/**` cannot reuse a binary
        // keyed against the nonexistent `src/dist`.
        let mut eligible = eligibility(args, cache_root);
        // The configuration is looked for in every directory above the entry.
        if eligible.is_ok()
            && project_root
                .ancestors()
                .any(package_has_unknown_build_hooks)
        {
            eligible = Err("package-codegen".to_string());
        }
        Self {
            args_key: args_key(args, &output_path, cache_root),
            manifest_path,
            cache_dir: cache_dir.to_path_buf(),
            output_path,
            target_name: args.target.clone().unwrap_or_else(|| "native".to_string()),
            input_path: args.input.clone(),
            project_root: project_root.to_path_buf(),
            cache_root: cache_root.to_path_buf(),
            eligible,
            started,
            asked,
        }
    }

    /// Does all but the program still stand as `rest` has it, the executable
    /// included?
    pub(super) fn stands(&self, rest: &RestOfBuild) -> bool {
        !disabled()
            && self.eligible.is_ok()
            && self.differs(&rest.manifest, &rest.walked).is_none()
            && rest
                .linked_with
                .as_ref()
                .is_some_and(|(inputs, then)| inputs.state().is_ok_and(|now| now == *then))
    }

    /// The executable of `rest` is that of the sources as they are now too:
    /// say so on disk, for a build that asks before it reads them.
    pub(super) fn write_with_sources_of_now(&self, rest: &RestOfBuild) {
        let mut manifest = rest.manifest.clone();
        for source in &mut manifest.sources {
            if rest.walked.contains(&source.path) {
                match file_fingerprint_from_str(&source.path) {
                    Ok(now) => *source = now,
                    Err(_) => return,
                }
            }
        }
        // The walks of this build may have asked something new that made no
        // difference to the program.
        let Ok(asked) = self.asked.questions() else {
            return;
        };
        let known: HashSet<_> = manifest
            .answers
            .iter()
            .map(|read| (read.ask, read.path.clone()))
            .collect();
        let new = asked
            .into_iter()
            .filter(|read| !known.contains(&(read.ask, read.path.clone())));
        manifest.answers.extend(new);
        let files = manifest.sources.iter().chain(&manifest.config_inputs);
        manifest.answers = answers_beside(manifest.answers, files);
        if !self.changed_meanwhile(&manifest.sources) {
            self.write(&manifest);
        }
    }

    /// Was one of `files` saved while the build ran? It may have been read
    /// before that. Not asked of the modules a build writes itself (the
    /// support module of CommonJS, a script string): it writes them before it
    /// reads them, from sources that are asked.
    fn changed_meanwhile(&self, files: &[FileFingerprint]) -> bool {
        let written = self.cache_dir.join("synthetic-modules");
        let written = written.canonicalize().unwrap_or(written);
        let saved = files
            .iter()
            .filter(|file| !Path::new(&file.path).starts_with(&written));
        saved.into_iter().any(|file| {
            let modified = fs::metadata(&file.path).and_then(|meta| meta.modified());
            modified.map_or(true, |modified| modified >= self.started)
        })
    }

    /// Is the executable on disk the one that the build of `rest` left?
    pub(super) fn has_executable_of(&self, rest: &RestOfBuild) -> bool {
        file_fingerprint(&self.output_path).is_ok_and(|found| found == rest.manifest.output)
    }

    pub(super) fn probe(&self) -> BuildCacheStats {
        if disabled() {
            return miss("disabled-by-env");
        }
        if verify_requested() {
            // There has to be a build to compare.
            return miss("dev-verify");
        }
        if let Err(reason) = &self.eligible {
            return miss(reason);
        }
        let raw = match fs::read_to_string(&self.manifest_path) {
            Ok(raw) => raw,
            Err(_) => return miss("manifest-missing"),
        };
        let manifest = match serde_json::from_str::<BuildCacheManifest>(&raw) {
            Ok(manifest) => manifest,
            Err(_) => return miss("manifest-invalid"),
        };
        if let Some(reason) = self.differs(&manifest, &BTreeSet::new()) {
            return miss(reason);
        }
        BuildCacheStats {
            hit: true,
            reason: "manifest-match".to_string(),
        }
    }

    /// The first thing that is not as `manifest` has it; the bytes of the
    /// `known` sources are not looked at.
    fn differs(
        &self,
        manifest: &BuildCacheManifest,
        known: &BTreeSet<String>,
    ) -> Option<&'static str> {
        if manifest.version != BUILD_CACHE_MANIFEST_VERSION {
            return Some("manifest-version");
        }
        if manifest.perry_version != env!("CARGO_PKG_VERSION") {
            return Some("perry-version");
        }
        if manifest.args_key != self.args_key {
            return Some("args");
        }
        if manifest.env != current_env() {
            return Some("env");
        }
        if manifest.input_path != absolute_identity(&self.input_path) {
            return Some("input-path");
        }
        if manifest.output_path != absolute_identity(&self.output_path) {
            return Some("output-path");
        }
        // Compare against the compiler RUNNING NOW, not the one the manifest
        // was written by. Re-fingerprinting `manifest.perry_build_id.path`
        // asks "is the binary I recorded still unchanged?", which is trivially
        // true whenever a DIFFERENT perry does the second build — its path is
        // not the recorded one, so the recorded binary sits there untouched
        // and the check passes. The cache then hands back the first compiler's
        // executable and skips the build entirely, reporting
        // `"hit": true, "reason": "manifest-match"` and printing nothing.
        //
        // That is not hypothetical: it cost a full false-regression hunt. A
        // probe compiled by a pre-fix perry kept its stale output when
        // recompiled by a fixed one, the fix read as not working, and the
        // phantom bisected onto an unrelated commit. `perry_version` above
        // does not cover it either — during pass development the version
        // rarely moves between rebuilds, which is the whole reason
        // `perry_build_id` exists (#544).
        if current_perry_fingerprint().ok() != Some(manifest.perry_build_id.clone()) {
            return Some("perry-build-id");
        }
        let sources = manifest.sources.iter();
        if verify_files(sources.filter(|source| !known.contains(&source.path))).is_err() {
            return Some("source");
        }
        // A newly added nested package.json can override a pruning contract.
        // Verifying only previously existing files misses that graph change.
        let config_paths =
            config_inputs_for(&manifest.sources, &self.project_root, &self.cache_root)
                .iter()
                .map(|path| absolute_identity(path))
                .collect::<BTreeSet<_>>();
        let recorded_config_paths = manifest
            .config_inputs
            .iter()
            .map(|input| input.path.clone())
            .collect::<BTreeSet<_>>();
        if config_paths != recorded_config_paths {
            return Some("config-paths");
        }
        if verify_files(manifest.config_inputs.iter()).is_err() {
            return Some("config");
        }
        if !manifest.answers.iter().all(FileRead::holds) {
            return Some("file-answer");
        }
        if verify_runtime_files(&manifest.runtime_inputs).is_err() {
            return Some("runtime-input");
        }
        if file_fingerprint(&self.output_path).ok() != Some(manifest.output.clone()) {
            return Some("output");
        }
        if verify_files(manifest.sidecar_outputs.iter()).is_err() {
            return Some("native-addon-sidecar");
        }
        None
    }

    pub(super) fn print_json_hit(&self, stats: &BuildCacheStats) -> Result<()> {
        let manifest = fs::read_to_string(&self.manifest_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<BuildCacheManifest>(&raw).ok());
        let (native_modules, js_modules) = manifest
            .as_ref()
            .map(|m| (m.native_modules, m.js_modules))
            .unwrap_or((0, 0));
        let result = serde_json::json!({
            "success": true,
            "output": self.output_path.to_string_lossy(),
            "native_modules": native_modules,
            "js_modules": js_modules,
            "build_cache": {
                "hit": stats.hit,
                "miss_reason": serde_json::Value::Null,
                "reason": stats.reason,
            },
            "codegen_cache": serde_json::Value::Null,
            "link_cache": {
                "linked": false,
                "skipped": true,
            },
        });
        println!("{}", serde_json::to_string(&result)?);
        Ok(())
    }

    pub(super) fn compile_result_for_hit(&self) -> CompileResult {
        CompileResult {
            output_path: self.output_path.clone(),
            target: self.target_name.clone(),
            bundle_id: None,
            codegen_cache_stats: None,
        }
    }

    /// Write down what the finished build rests on, for the next one. Handed
    /// back for a session, which keeps it in memory; or why there is nothing
    /// to hand back.
    pub(super) fn write_manifest_after_success(
        &self,
        stats: &mut BuildCacheStats,
        ctx: &CompilationContext,
        link: FinishedLink<'_>,
    ) -> Result<RestOfBuild, String> {
        if ctx.has_build_time_execution {
            // Source hashes cannot describe arbitrary build-time file reads.
            // Remove an older non-macro manifest as well as refusing a new one.
            let _ = fs::remove_file(&self.manifest_path);
        }
        let manifest = match self.refusal(ctx, link.failed_modules) {
            Some(reason) => Err(reason),
            None => self.build_manifest(ctx, link),
        };
        stats.reason = match &manifest {
            Err(reason) => reason.clone(),
            Ok(manifest) => self.write(manifest).to_string(),
        };
        let manifest = manifest?;
        // The modules and what resolving them read are the walks' to compare. A
        // file the program embeds is read by the rest too.
        let mut walked: BTreeSet<&PathBuf> = ctx.native_modules.keys().collect();
        walked.extend(&ctx.resolve_inputs);
        for (_, embedded) in &ctx.embedded_assets {
            walked.remove(embedded);
        }
        Ok(RestOfBuild {
            manifest,
            walked: walked.into_iter().map(|p| absolute_identity(p)).collect(),
            linked_with: None,
        })
    }

    /// Why this build is not one a later build can stand for.
    fn refusal(&self, ctx: &CompilationContext, failed_modules: usize) -> Option<String> {
        if ctx.has_build_time_execution {
            return Some("build-time-execution".to_string());
        }
        if disabled() {
            return Some("disabled-by-env".to_string());
        }
        if let Err(reason) = &self.eligible {
            return Some(reason.clone());
        }
        let reason = if failed_modules > 0 {
            // Its errors are to be seen again.
            "failed-modules"
        } else if ctx.analysis_out_of_memory {
            // The default limit is the computer's: no key says it.
            "analysis-out-of-memory"
        } else if ctx.needs_ui
            || ctx.needs_geisterhand
            || ctx.needs_plugins
            || ctx.needs_wasm_runtime
        {
            "complex-runtime"
        } else if !ctx.native_libraries.is_empty() {
            "native-libraries"
        } else if !ctx.js_modules.is_empty() {
            "js-modules"
        } else {
            return None;
        };
        Some(reason.to_string())
    }

    /// What came of writing `manifest`.
    fn write(&self, manifest: &BuildCacheManifest) -> &'static str {
        let Some(parent) = self.manifest_path.parent() else {
            return "manifest-parent";
        };
        if fs::create_dir_all(parent).is_err() {
            return "manifest-dir";
        }
        let Ok(bytes) = serde_json::to_vec_pretty(manifest) else {
            return "manifest-serialize";
        };
        let tmp = self.manifest_path.with_extension("json.tmp");
        if fs::write(&tmp, bytes).is_ok() && fs::rename(&tmp, &self.manifest_path).is_ok() {
            "stored"
        } else {
            let _ = fs::remove_file(&tmp);
            "manifest-write"
        }
    }

    fn build_manifest(
        &self,
        ctx: &CompilationContext,
        link: FinishedLink<'_>,
    ) -> Result<BuildCacheManifest, String> {
        let FinishedLink {
            output_path,
            target,
            compiled_features,
            object_fingerprints,
            runtime_inputs,
            keeps_debug_data,
            failed_modules: _,
        } = link;
        let mut source_paths = ctx.native_modules.keys().cloned().collect::<BTreeSet<_>>();
        source_paths.extend(ctx.resolve_inputs.iter().cloned());
        // Graph-discovered assets (including `/$bunfs/root/...` literals) are
        // not necessarily modules. Fingerprint their source bytes alongside
        // modules so changing an embedded file cannot reuse a stale binary.
        source_paths.extend(ctx.embedded_assets.iter().map(|(_, path)| path.clone()));
        for addon in ctx.native_addons.values() {
            source_paths.extend(
                super::native_addon_sidecar::addon_payload(ctx, addon)
                    .map_err(|_| "native-addon-payload".to_string())?
                    .files,
            );
        }
        let sources = source_paths
            .iter()
            .map(|path| file_fingerprint(path.as_path()))
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(|_| "source-fingerprint".to_string())?;
        let config_inputs = config_inputs_for(&sources, &self.project_root, &self.cache_root)
            .into_iter()
            .map(|path| file_fingerprint(path.as_path()))
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(|_| "config-fingerprint".to_string())?;
        if self.changed_meanwhile(&sources) || self.changed_meanwhile(&config_inputs) {
            return Err("input-changed-during-build".to_string());
        }
        // The build asked before it made its cache directory, and the next one
        // asks after.
        if let Some(parent) = self.manifest_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        BuildLog::made(&self.manifest_path);
        let answers = self
            .asked
            .questions()
            .map_err(|_| "file-answers".to_string())?;
        let answers = answers_beside(answers, sources.iter().chain(&config_inputs));
        // The effects table codegen reads lies beside its archive.
        let effects = runtime_inputs.iter().map(|path| {
            let mut name = path.clone().into_os_string();
            name.push(".gc-effects");
            PathBuf::from(name)
        });
        let effects: Vec<PathBuf> = effects.collect();
        let runtime_inputs = runtime_inputs
            .iter()
            .chain(&effects)
            .filter(|p| p.exists())
            .map(|path| runtime_fingerprint(path, keeps_debug_data))
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(|_| "runtime-fingerprint".to_string())?;
        let sidecar_outputs = if ctx.native_addons.is_empty() {
            Vec::new()
        } else {
            let root = super::native_addon_sidecar::sidecar_root(output_path)
                .map_err(|_| "sidecar-output".to_string())?;
            walkdir::WalkDir::new(root)
                .into_iter()
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.path().is_file())
                .map(|entry| file_fingerprint(entry.path()))
                .collect::<std::io::Result<Vec<_>>>()
                .map_err(|_| "sidecar-output".to_string())?
        };
        Ok(BuildCacheManifest {
            version: BUILD_CACHE_MANIFEST_VERSION,
            perry_version: env!("CARGO_PKG_VERSION").to_string(),
            perry_build_id: current_perry_fingerprint().map_err(|_| "perry-fingerprint")?,
            args_key: self.args_key.clone(),
            env: current_env(),
            input_path: absolute_identity(&self.input_path),
            output_path: absolute_identity(output_path),
            target: target.unwrap_or("native").to_string(),
            compiled_features: compiled_features.to_vec(),
            sources,
            config_inputs,
            answers,
            runtime_inputs,
            object_fingerprints: object_fingerprints.to_vec(),
            native_modules: ctx.native_modules.len(),
            js_modules: ctx.js_modules.len(),
            output: file_fingerprint(output_path).map_err(|_| "output-fingerprint".to_string())?,
            sidecar_outputs,
        })
    }
}

/// `PERRY_DISABLE_BUILD_CACHE=1`: no build stands for a later one, neither on
/// disk nor in a session.
fn disabled() -> bool {
    std::env::var("PERRY_DISABLE_BUILD_CACHE").ok().as_deref() == Some("1")
}

/// `answers` without the texts that `files` fingerprints as they were read.
fn answers_beside<'f>(
    mut answers: Vec<FileRead>,
    files: impl Iterator<Item = &'f FileFingerprint>,
) -> Vec<FileRead> {
    let known: HashMap<_, _> = files
        .map(|file| (Path::new(&file.path), &file.sha256))
        .collect();
    answers.retain(|read| match &read.answer {
        Answer::Content(digest) if read.ask == Ask::Bytes => known
            .get(read.path.as_path())
            .is_none_or(|sha256| **sha256 != perry_codec::hex::encode(digest)),
        _ => true,
    });
    answers
}

fn miss(reason: &str) -> BuildCacheStats {
    BuildCacheStats {
        hit: false,
        reason: reason.to_string(),
    }
}

/// Targets whose output is not a native object set, so the object cache cannot serve them.
pub(super) fn is_non_native_target(target: Option<&str>) -> bool {
    matches!(
        target,
        Some("web-legacy")
            | Some("ios-widget")
            | Some("ios-widget-simulator")
            | Some("watchos-widget")
            | Some("watchos-widget-simulator")
            | Some("android-widget")
            | Some("wearos-tile")
    )
}

fn eligibility(args: &CompileArgs, project_root: &Path) -> Result<(), String> {
    if perry_codegen::fallback_diag::enabled() {
        return Err("fallback-diagnostics".to_string());
    }
    if args.no_cache {
        return Err("no-cache".to_string());
    }
    if args.no_link {
        return Err("no-link".to_string());
    }
    if args.output_type != "executable" {
        return Err("library-output".to_string());
    }
    if is_non_native_target(args.target.as_deref()) {
        return Err("non-native-target".to_string());
    }
    if args.bundle_extensions.is_some() {
        return Err("bundle-extensions".to_string());
    }
    // The manifest is written during collection, which a hit skips.
    if args.emit_intents.is_some() {
        return Err("emit-intents".to_string());
    }
    // The annotations come from codegen, which a hit skips.
    if args.compiler.emit_types.is_some() {
        return Err("emit-types".to_string());
    }
    // Asset modules are generated from directory contents before collection.
    // Keep the build-level cache conservative until its manifest fingerprints
    // those directories; object/link caches still apply within the build.
    if !args.asset_module.is_empty() {
        return Err("asset-module".to_string());
    }
    // Aliases change resolution without appearing in any source file.
    if !args.module_alias.is_empty() {
        return Err("module-alias".to_string());
    }
    if args.enable_wasm_runtime {
        return Err("wasm-runtime".to_string());
    }
    if args.type_check {
        return Err("type-check".to_string());
    }
    if args.compiler.print_hir
        || args.compiler.trace.is_some()
        || args.compiler.focus.is_some()
        || std::env::var("PERRY_COLLECT_ONLY").ok().as_deref() == Some("1")
    {
        return Err("diagnostic-mode".to_string());
    }
    if args.compiler.typed_feedback_profile.is_some()
        || args.compiler.typed_feedback_sites.is_some()
    {
        return Err("typed-feedback-profile".to_string());
    }
    if args.compiler.explain_lowering {
        return Err("explain-lowering".to_string());
    }
    // So must a CTEVAL build: the candidate set comes from codegen.
    // An explicit CTEVAL build writes its reports, so it must run; a default
    // one is cached like any other (its image is a function of the inputs).
    if perry_codegen::codegen::cteval::mode() == perry_codegen::codegen::cteval::Mode::Explicit {
        return Err("cteval".to_string());
    }
    // A reach census must run even when an identical finished build exists.
    if std::env::var_os("PERRY_REACH_REPORT").is_some() {
        return Err("reach-report".to_string());
    }
    // So must the retained-source census: its ranges come from codegen.
    if std::env::var_os("PERRY_SOURCE_NEED_REPORT").is_some() {
        return Err("source-need-report".to_string());
    }
    // Keeping all retained source changes the binary without changing inputs.
    if std::env::var_os("PERRY_RETAIN_ALL_SOURCE").is_some() {
        return Err("retain-all-source".to_string());
    }
    // #6952: a cached build reuses the finished binary and never runs codegen,
    // so the report would be empty. Same reasoning as explain-lowering above.
    if args.compiler.opt_report.is_some() {
        return Err("opt-report".to_string());
    }
    if std::env::var("PERRY_OUTLINE_ENTRY_REPORT").is_ok() {
        return Err("outline-entry-report".to_string());
    }
    // #9847: same reasoning as `opt-report` above. A cached build reuses the
    // finished binary and never lowers HIR, so the native-instance report
    // would print nothing — and nothing is indistinguishable from "no tag was
    // ever registered", which is the reading this diagnostic exists to make
    // impossible.
    if std::env::var("PERRY_NATIVEINST_DIAG").is_ok() {
        return Err("nativeinst-diag".to_string());
    }

    // #9843: same reasoning as `opt-report` above, and the reason it is not
    // optional. A cached build reuses the finished binary and never lowers
    // HIR, so the segment-view counter would print nothing — and "nothing"
    // reads exactly like "the tier never fired", which is the phantom-green
    // this campaign keeps hitting. Excluded from the cache so a zero is a
    // measured zero.
    if std::env::var("PERRY_SEGVIEW_DIAG").is_ok() {
        return Err("segview-diag".to_string());
    }
    if args.compiler.verify_native_regions || args.checks.emit_attest || args.checks.emit_sandbox {
        return Err("sidecar-or-verify".to_string());
    }
    if std::env::var("PERRY_NO_CACHE").ok().as_deref() == Some("1") {
        return Err("no-cache-env".to_string());
    }
    if super::object_cache::check_key_slice() {
        return Err("check-key-slice".to_string());
    }
    if perry_codegen::unit_cache::check_requested() {
        return Err("check-unit-cache".to_string());
    }
    if has_resource_copy_side_effects(project_root) {
        return Err("resource-dirs".to_string());
    }
    if package_has_unknown_build_hooks(project_root) {
        return Err("package-codegen".to_string());
    }
    if entry_uses_precompile(&args.input) {
        return Err("precompile".to_string());
    }
    Ok(())
}

fn package_has_unknown_build_hooks(project_root: &Path) -> bool {
    let pkg = project_root.join("package.json");
    if pkg.exists() {
        let Ok(raw) = fs::read_to_string(pkg) else {
            return true;
        };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return true;
        };
        if json.pointer("/perry/codegen").is_some() || json.pointer("/perry/i18n").is_some() {
            return true;
        }
    }

    let toml = project_root.join("perry.toml");
    if toml.exists() {
        let Ok(raw) = fs::read_to_string(toml) else {
            return true;
        };
        if raw.contains("codegen") || raw.contains("i18n") {
            return true;
        }
    }

    false
}

fn has_resource_copy_side_effects(project_root: &Path) -> bool {
    ["logo", "assets", "resources", "images"]
        .into_iter()
        .any(|name| project_root.join(name).exists())
}

fn entry_uses_precompile(input: &Path) -> bool {
    fs::read_to_string(input)
        .map(|src| src.contains("precompile("))
        .unwrap_or(true)
}

fn args_key(args: &CompileArgs, output_path: &Path, project_root: &Path) -> String {
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, "args-debug", &format!("{args:?}"));
    match super::defines::load(project_root, &args.define) {
        Ok(defines) => hash_field(
            &mut hasher,
            "defines",
            &serde_json::to_string(&defines).unwrap(),
        ),
        Err(error) => hash_field(&mut hasher, "defines-error", &error.to_string()),
    }
    hash_field(&mut hasher, "input", &absolute_identity(&args.input));
    hash_field(&mut hasher, "output", &absolute_identity(output_path));
    if let Some(root) = &args.bunfs_root {
        // Adding/removing/changing loader metadata changes registration code,
        // even when every JS module and embedded byte is otherwise unchanged.
        match fs::read(root.join("unbun-manifest.json")) {
            Ok(bytes) => hash_field(
                &mut hasher,
                "bunfs-loader-manifest",
                &perry_codec::hex::encode(Sha256::digest(bytes)),
            ),
            Err(error) => hash_field(
                &mut hasher,
                "bunfs-loader-manifest-absent",
                &format!("{:?}", error.kind()),
            ),
        }
    }
    // `--function-order` names a file that a new recording rewrites in place:
    // the layout follows its content, not its path.
    if let Some(order) = &args.speed.function_order {
        match fs::read(order) {
            Ok(bytes) => hash_field(
                &mut hasher,
                "function-order",
                &perry_codec::hex::encode(Sha256::digest(bytes)),
            ),
            Err(error) => hash_field(
                &mut hasher,
                "function-order-absent",
                &format!("{:?}", error.kind()),
            ),
        }
    }
    hash_field(
        &mut hasher,
        "target",
        args.target.as_deref().unwrap_or("native"),
    );
    hash_field(&mut hasher, "output-type", &args.output_type);
    hash_field(
        &mut hasher,
        "features",
        args.features.as_deref().unwrap_or(""),
    );
    // #5731 — fold the resolved embedded-asset set into the key. `{args:?}`
    // covers `--embed` patterns but not `perry.embed` / `[compile] embed`
    // config nor the files' state, so without this an edit to an embedded file
    // (with no pattern change) would reuse a stale cached binary. Key on each
    // asset's name + size + mtime rather than re-reading and hashing the full
    // contents here — the bytes are already streamed into the binary at embed
    // time, and size+mtime is the conventional, cheap freshness signal (a fresh
    // checkout bumps mtime → safe rebuild; the only miss is a content change
    // that preserves both size and mtime, which real edits don't do).
    //
    // Fail closed on resolution / per-asset stat failures. `run_pipeline`
    // treats `resolve_embedded_assets` as fatal (the `?` at its embed step), so
    // the cache must not let a broken `perry.embed` / `[compile] embed` config —
    // or a file that vanished or can't be stat'd — silently drop the embed
    // inputs and fall back to the non-embed key, which could reuse a stale
    // manifest and mask the error. Folding a sentinel field on every error path
    // makes the key diverge from any successful build (which never emits these
    // field names), so the probe misses, `run_pipeline` re-runs, and the real
    // error surfaces instead of a stale binary.
    match super::embed::resolve_embedded_assets(&args.embed, project_root) {
        Ok(assets) => {
            for (name, path) in &assets {
                hash_field(&mut hasher, "embed-name", name);
                match fs::metadata(path) {
                    Ok(meta) => {
                        hash_field(&mut hasher, "embed-size", &meta.len().to_string());
                        match meta
                            .modified()
                            .ok()
                            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                        {
                            Some(dur) => hash_field(
                                &mut hasher,
                                "embed-mtime",
                                &format!("{}.{:09}", dur.as_secs(), dur.subsec_nanos()),
                            ),
                            None => hash_field(&mut hasher, "embed-mtime-unavailable", name),
                        }
                    }
                    Err(e) => hash_field(&mut hasher, "embed-stat-error", &format!("{name}: {e}")),
                }
            }
        }
        Err(e) => hash_field(&mut hasher, "embed-resolve-error", &e.to_string()),
    }
    perry_codec::hex::encode(hasher.finalize())
}

fn default_output_path(args: &CompileArgs) -> PathBuf {
    if let Some(output) = &args.output {
        return super::output_path::requested_output_path(
            output.clone(),
            args.output_type == "dylib",
            args.output_type == "staticlib",
            args.target.as_deref(),
        );
    }
    let raw_stem = args
        .input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let stem = crate::commands::sanitize::sanitize_for_linker_argv(raw_stem);
    // Same helper the compile pipeline links with (#5740) — the cache
    // fingerprints the output file, so a divergence here means it stats a path
    // the build never wrote (Android used to land on the bare stem `app` while
    // the link produced `libapp.so`).
    if args.output_type == "cdylib" {
        return super::output_path::c_library_path(args.target.as_deref(), &stem);
    }
    if args.output_type == "cstaticlib" {
        return super::output_path::c_archive_path(args.target.as_deref(), &stem);
    }
    super::output_path::default_output_path(
        args.output_type == "dylib",
        args.output_type == "staticlib",
        args.target.as_deref(),
        &stem,
    )
}

fn current_env() -> Vec<EnvFingerprint> {
    let mut env: Vec<EnvFingerprint> = COMPILE_ENV_VARS
        .iter()
        .map(|name| EnvFingerprint {
            name: (*name).to_string(),
            value: compile_env_value(name),
        })
        .collect();
    env.extend(runtime_feature_fingerprint(
        gc_instruments_requested(),
        hot_diag_requested(),
        gc_trace_requested(),
        gc_diagnostics_requested(),
        gc_collector_diagnostics_requested(),
    ));
    // A debug build links with another linker than a build whose user exported
    // the same `PERRY_LL_OPT_LEVEL`.
    env.push(EnvFingerprint {
        name: "debug-build-linker".to_string(),
        value: super::link::debug_build_linker(),
    });
    env
}

fn runtime_feature_fingerprint(
    gc_instruments: bool,
    hot_diag: bool,
    gc_trace: bool,
    gc_diagnostics: bool,
    gc_collector_diagnostics: bool,
) -> [EnvFingerprint; 5] {
    [
        ("runtime-feature:gc-instruments", gc_instruments),
        ("runtime-feature:hot-diag", hot_diag),
        ("runtime-feature:gc-trace", gc_trace),
        ("runtime-feature:gc-diagnostics", gc_diagnostics),
        (
            "runtime-feature:gc-collector-diagnostics",
            gc_collector_diagnostics,
        ),
    ]
    .map(|(name, enabled)| EnvFingerprint {
        name: name.to_string(),
        value: Some(enabled.to_string()),
    })
}

fn current_perry_fingerprint() -> std::io::Result<FileFingerprint> {
    let exe = std::env::current_exe()?;
    let Some(id) = super::object_cache::linker_build_id() else {
        return known_fingerprint(&exe);
    };
    Ok(FileFingerprint {
        path: absolute_identity(&exe),
        size: 0,
        sha256: format!("build-id:{id}"),
    })
}

fn config_inputs_for(
    sources: &[FileFingerprint],
    project_root: &Path,
    cache_root: &Path,
) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    // The nearest one of each name above the entry counts, and `perry.toml`
    // may lie above the nearest `package.json`.
    for dir in project_root.ancestors().chain([cache_root]) {
        for name in [
            "package.json",
            "perry.json",
            "perry.toml",
            "tsconfig.json",
            "perry.lock",
        ] {
            let path = dir.join(name);
            if path.exists() {
                out.insert(path);
            }
        }
    }
    for source in sources {
        out.extend(super::resolve::tsconfig_paths::jsx_config(Path::new(&source.path)).1);
        let mut dir = PathBuf::from(&source.path);
        dir.pop();
        loop {
            // Union of both sides: each change here is a cache KEY, so
            // dropping either entry leaves a stale build when that file moves.
            for name in ["package.json", "perry.json", "perry.toml", "tsconfig.json"] {
                let candidate = dir.join(name);
                if candidate.exists() {
                    out.insert(candidate);
                }
            }
            if dir == project_root || !dir.pop() {
                break;
            }
        }
    }
    out
}

fn verify_files<'f>(files: impl Iterator<Item = &'f FileFingerprint>) -> Result<(), ()> {
    for expected in files {
        if file_fingerprint_from_str(&expected.path).map_err(|_| ())? != *expected {
            return Err(());
        }
    }
    Ok(())
}

/// The same for the files a build is made with, which are large and stay.
fn verify_runtime_files(files: &[FileFingerprint]) -> Result<(), ()> {
    let stands = |file: &FileFingerprint| {
        let whole = !file.sha256.starts_with(LINKED);
        runtime_fingerprint(Path::new(&file.path), whole).is_ok_and(|found| found == *file)
    };
    files.iter().all(stands).then_some(()).ok_or(())
}

/// Starts the digest of an archive that leaves out its debug data.
const LINKED: &str = "linked:";

/// The fingerprint of an archive, or of a table beside it. Only an executable
/// that keeps debug data depends on what the archive's debug sections hold.
fn runtime_fingerprint(path: &Path, keeps_debug_data: bool) -> std::io::Result<FileFingerprint> {
    if keeps_debug_data || !is_archive(path) {
        return known_fingerprint(path);
    }
    let key = super::gc_effects_sidecar::known_archive_key(path).map_err(std::io::Error::other)?;
    Ok(FileFingerprint {
        path: absolute_identity(path),
        size: key.size,
        sha256: format!("{LINKED}{}", key.sha256),
    })
}

/// The fingerprint of a compiler, linker or archive, read once per process:
/// again only when its size or modification time changed.
pub(super) fn known_fingerprint(path: &Path) -> std::io::Result<FileFingerprint> {
    static KNOWN: ByStamp<FileFingerprint> = ByStamp::new();
    let stamp = file_stamp(path);
    if let Some(found) = stamp.and_then(|stamp| KNOWN.get(path, stamp)) {
        return Ok(found);
    }
    let found = file_fingerprint(path)?;
    if let Some(stamp) = stamp {
        KNOWN.put(path, stamp, found.clone());
    }
    Ok(found)
}

fn file_fingerprint_from_str(path: &str) -> std::io::Result<FileFingerprint> {
    file_fingerprint(Path::new(path))
}

fn file_fingerprint(path: &Path) -> std::io::Result<FileFingerprint> {
    let path_identity = absolute_identity(path);
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut size = 0_u64;
    let mut buf = [0_u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        hasher.update(&buf[..n]);
    }
    Ok(FileFingerprint {
        path: path_identity,
        size,
        sha256: perry_codec::hex::encode(hasher.finalize()),
    })
}

fn absolute_identity(path: &Path) -> String {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    if let Ok(canonical) = absolute.canonicalize() {
        return canonical.to_string_lossy().into_owned();
    }

    absolute
        .parent()
        .and_then(|parent| {
            let file_name = absolute.file_name()?;
            Some(
                parent
                    .canonicalize()
                    .unwrap_or_else(|_| parent.to_path_buf())
                    .join(file_name),
            )
        })
        .unwrap_or(absolute)
        .to_string_lossy()
        .into_owned()
}

fn hash_field(hasher: &mut Sha256, name: &str, value: &str) {
    hasher.update(name.as_bytes());
    hasher.update([0]);
    hasher.update(value.as_bytes());
    hasher.update([0xff]);
}

fn short_hash(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let hex = perry_codec::hex::encode(hasher.finalize());
    hex[..16].to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn emit_intents_is_never_served_from_the_build_cache() {
        use clap::Parser;
        #[derive(Parser)]
        struct TestCli {
            #[command(flatten)]
            args: super::CompileArgs,
        }
        let root = std::path::Path::new(".");
        let args = TestCli::parse_from(["perry", "app.ts", "--emit-intents", "i.json"]).args;
        assert_eq!(
            super::eligibility(&args, root),
            Err("emit-intents".to_string())
        );
    }

    use perry_parser::reads::{self, AskPath};
    use sha2::{Digest, Sha256};

    use super::{
        Answer, Ask, BUILD_CACHE_MANIFEST_VERSION, BuildCacheManifest, BuildCacheProbe, BuildLog,
        COMPILE_ENV_VARS, CompilationContext, FileRead, LinkInputs, RestOfBuild, absolute_identity,
        answers_beside, current_env, current_perry_fingerprint, file_fingerprint,
        file_fingerprint_from_str, runtime_fingerprint, verify_runtime_files,
    };
    use crate::commands::compile::link::input_file_digest;

    #[test]
    fn current_env_fingerprints_runtime_features_in_isolated_processes() {
        const CHILD_MARKER: &str = "PERRY_BUILD_CACHE_FEATURE_TEST_CHILD";
        const EXPECTED: &str = "PERRY_BUILD_CACHE_FEATURE_TEST_EXPECTED";

        if std::env::var_os(CHILD_MARKER).is_some() {
            let expected = std::env::var(EXPECTED).expect("child expected-feature marker");
            let actual = current_env()
                .into_iter()
                .filter_map(|entry| {
                    let name = entry.name.strip_prefix("runtime-feature:")?;
                    Some(format!("{name}={}", entry.value?))
                })
                .collect::<Vec<_>>()
                .join(",");
            assert_eq!(actual, expected);
            return;
        }

        // Isolate environment-mutating cases in child test processes so this
        // remains safe alongside the other parallel build-cache tests.
        let cases = [
            (
                &[][..],
                "gc-instruments=false,hot-diag=false,gc-trace=false,gc-diagnostics=false,gc-collector-diagnostics=false",
            ),
            (
                &[("PERRY_GC_INSTRUMENTS", "1")][..],
                "gc-instruments=true,hot-diag=true,gc-trace=false,gc-diagnostics=false,gc-collector-diagnostics=false",
            ),
            (
                &[("PERRY_GC_SCHEDULE_SEED", "1")][..],
                "gc-instruments=true,hot-diag=false,gc-trace=false,gc-diagnostics=false,gc-collector-diagnostics=false",
            ),
            (
                &[("PERRY_GC_SCHEDULE_SEED", "7")][..],
                "gc-instruments=true,hot-diag=false,gc-trace=false,gc-diagnostics=false,gc-collector-diagnostics=false",
            ),
            (
                &[("PERRY_ENUM_DIAG", "1")][..],
                "gc-instruments=false,hot-diag=true,gc-trace=false,gc-diagnostics=false,gc-collector-diagnostics=false",
            ),
            (
                &[("PERRY_GC_TRACE", "1")][..],
                "gc-instruments=false,hot-diag=false,gc-trace=true,gc-diagnostics=true,gc-collector-diagnostics=true",
            ),
            (
                &[("PERRY_GC_LOG", "1")][..],
                "gc-instruments=false,hot-diag=false,gc-trace=false,gc-diagnostics=true,gc-collector-diagnostics=false",
            ),
            (
                &[("PERRY_GC_DIAG", "1")][..],
                "gc-instruments=false,hot-diag=false,gc-trace=false,gc-diagnostics=true,gc-collector-diagnostics=true",
            ),
            (
                &[("PERRY_GC_VERIFY_EVACUATION", "1")][..],
                "gc-instruments=false,hot-diag=false,gc-trace=false,gc-diagnostics=true,gc-collector-diagnostics=true",
            ),
            (
                &[("PERRY_GC_DIAG", "0")][..],
                "gc-instruments=false,hot-diag=false,gc-trace=false,gc-diagnostics=false,gc-collector-diagnostics=false",
            ),
        ];

        for (env, expected) in cases {
            let mut child =
                std::process::Command::new(std::env::current_exe().expect("test executable path"));
            child
                .arg("current_env_fingerprints_runtime_features_in_isolated_processes")
                .arg("--nocapture")
                .env_clear()
                .env(CHILD_MARKER, "1")
                .env(EXPECTED, expected);
            // The system finds the libraries of the test program through it.
            #[cfg(windows)]
            child.env("PATH", std::env::var_os("PATH").unwrap_or_default());
            for (name, value) in env {
                child.env(name, value);
            }
            let output = child.output().expect("run isolated feature test");
            assert!(
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
                "isolated feature test did not pass exactly one test. stdout: {}\nstderr: {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
        }
    }

    /// The build cache must compare against the compiler RUNNING NOW, not the
    /// one that wrote the manifest.
    ///
    /// The bug this pins: the check used to re-fingerprint the path recorded in
    /// the manifest and compare it to the recorded value. That asks "is the
    /// binary I recorded still unchanged?", which is trivially true when a
    /// DIFFERENT perry runs the second build — the recorded binary is sitting
    /// right where it was. The cache then reported `manifest-match`, skipped
    /// the build, and handed back the first compiler's executable while
    /// printing nothing and exiting 0.
    ///
    /// `perry_version` does not cover this: during pass development the
    /// version rarely moves between rebuilds, which is why `perry_build_id`
    /// exists at all (#544).
    #[test]
    fn a_manifest_from_another_compiler_does_not_match_this_one() {
        // Stand in for "the compiler that wrote the manifest": any other file
        // that exists and is not this executable. Its own fingerprint is
        // self-consistent, which is exactly what made the old check pass.
        let other = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let recorded = file_fingerprint(&other).expect("fingerprint the stand-in");
        assert_eq!(
            file_fingerprint_from_str(&recorded.path).ok(),
            Some(recorded.clone()),
            "precondition: the recorded binary is unchanged on disk, so the OLD \
             check would have passed here — without this the test proves nothing"
        );

        let running = current_perry_fingerprint().expect("fingerprint the test binary");
        assert_ne!(
            running, recorded,
            "a manifest written by a different compiler must not match"
        );
    }

    #[test]
    fn a_kept_build_stands_until_something_it_rests_on_changes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let project = dir.path().join("app/src");
        std::fs::create_dir_all(&project).expect("directories");
        let at = |name: &str| project.join(name);
        let write = |name: &str, text: &str| std::fs::write(at(name), text).expect("write");
        let files = ["package.json", "libx.a", "ld", "read.json", "out"];
        for file in files.into_iter().chain(["in.ts"]) {
            write(file, "{}");
        }
        let started_at = |started| BuildCacheProbe {
            args_key: "args".to_string(),
            manifest_path: at("manifest.json"),
            cache_dir: at("cache"),
            output_path: at("out"),
            target_name: "native".to_string(),
            input_path: at("in.ts"),
            project_root: project.clone(),
            cache_root: project.clone(),
            eligible: Ok(()),
            started,
            asked: BuildLog::open(),
        };
        // Whatever the test writes was there before.
        let probe = started_at(std::time::SystemTime::now() + std::time::Duration::from_secs(3600));
        let print = |name: &str| file_fingerprint(&at(name)).expect("fingerprint");
        let rest = || RestOfBuild {
            manifest: BuildCacheManifest {
                version: BUILD_CACHE_MANIFEST_VERSION,
                perry_version: env!("CARGO_PKG_VERSION").to_string(),
                perry_build_id: current_perry_fingerprint().expect("this binary"),
                args_key: "args".to_string(),
                env: current_env(),
                input_path: absolute_identity(&at("in.ts")),
                output_path: absolute_identity(&at("out")),
                target: "native".to_string(),
                compiled_features: Vec::new(),
                sources: vec![print("in.ts"), print("read.json")],
                config_inputs: vec![print("package.json")],
                answers: vec![FileRead {
                    ask: Ask::IsFile,
                    path: at("absent.ts"),
                    answer: Answer::Is(false),
                }],
                runtime_inputs: vec![
                    runtime_fingerprint(&at("libx.a"), false).expect("fingerprint"),
                ],
                object_fingerprints: Vec::new(),
                native_modules: 1,
                js_modules: 0,
                output: print("out"),
                sidecar_outputs: Vec::new(),
            },
            walked: [absolute_identity(&at("in.ts"))].into(),
            linked_with: None,
        };
        let inputs = LinkInputs::of_file(at("ld"));
        let rest = || rest().linked_with(Some(&inputs), &probe).expect("known");
        let kept = rest();
        assert!(probe.stands(&kept));
        let later = started_at(std::time::SystemTime::UNIX_EPOCH);
        assert!(rest().linked_with(Some(&inputs), &later).is_err());
        std::fs::create_dir_all(at("cache/synthetic-modules")).expect("directories");
        write("cache/synthetic-modules/a.mjs", "");
        assert!(later.changed_meanwhile(&[print("in.ts")]));
        assert!(!later.changed_meanwhile(&[print("cache/synthetic-modules/a.mjs")]));
        assert!(rest().linked_with(None, &probe).is_err());
        assert_eq!(kept.first_difference(&rest()), None);
        for file in files {
            write(file, "{ }");
            assert!(!probe.stands(&kept), "{file} changed");
            assert!(kept.first_difference(&rest()).is_some(), "{file} changed");
            write(file, "{}");
            assert!(probe.stands(&kept), "{file} is as it was");
        }
        write("in.ts", "{ }");
        assert!(probe.stands(&kept), "the walks tell of modules");
        std::fs::write(&probe.manifest_path, "none").expect("write");
        assert!(!probe.probe().hit);
        // A question only this build's walks asked goes along.
        assert!(!at("nearer.ts").ask_is_file());
        probe.write_with_sources_of_now(&kept);
        only_answers_below(&project, &probe.manifest_path);
        assert!(probe.probe().hit, "the disk knows the module as it is now");
        for absent in ["absent.ts", "nearer.ts"] {
            write(absent, "");
            assert_eq!(probe.probe().reason, "file-answer");
            assert_eq!(probe.stands(&kept), absent == "nearer.ts");
            std::fs::remove_file(at(absent)).expect("remove");
        }
        write("in.ts", "{}");
        assert!(!probe.probe().hit);
        write("in.ts", "{ }");
        assert_eq!(kept.first_difference(&rest()), None);
        std::fs::remove_file(at("out")).expect("remove");
        assert!(!probe.stands(&kept), "the executable is gone");
        write("out", "{}");
        for config in [at("tsconfig.json"), dir.path().join("perry.toml")] {
            std::fs::write(&config, "").expect("write");
            assert!(!probe.stands(&kept), "{config:?} came");
            std::fs::remove_file(&config).expect("remove");
        }
        let mut other = rest();
        other.manifest.env[0].value = Some("another value".to_string());
        assert!(!probe.stands(&other), "an environment variable changed");
        assert!(kept.first_difference(&other).is_some());
        let refused = BuildCacheProbe {
            eligible: Err("no-cache".to_string()),
            ..probe
        };
        assert!(!refused.stands(&kept));
    }

    /// An archive of one ELF object with a code and a debug section.
    fn archive(code: &[u8; 8], debug: &[u8; 8]) -> Vec<u8> {
        let names = b"\0.text\0.debug_info\0.shstrtab\0\0\0";
        let mut elf = b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0".to_vec();
        // ET_REL, EM_AARCH64, version, entry, program headers, section headers.
        elf.extend([1, 0, 183, 0, 1, 0, 0, 0]);
        elf.extend([0; 16]);
        let headers = 64 + 16 + names.len() as u64;
        elf.extend(headers.to_le_bytes());
        elf.extend([0, 0, 0, 0, 64, 0, 0, 0, 0, 0, 64, 0, 4, 0, 3, 0]);
        elf.extend(code);
        elf.extend(debug);
        elf.extend(names);
        elf.extend([0; 64]);
        let sections = [
            (1u32, 1u32, 6u64, 64u64, 8),
            (7, 1, 0, 72, 8),
            (19, 3, 0, 80, names.len()),
        ];
        for (name, kind, flags, offset, size) in sections {
            elf.extend(name.to_le_bytes());
            elf.extend(kind.to_le_bytes());
            for field in [flags, 0, offset, size as u64, 0, 1, 0] {
                elf.extend(field.to_le_bytes());
            }
        }
        let head = format!(
            "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
            "a.o/",
            0,
            0,
            0,
            644,
            elf.len()
        );
        [b"!<arch>\n", head.as_bytes(), &elf].concat()
    }

    #[test]
    fn an_archive_counts_with_its_debug_data_only_where_the_output_keeps_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("libx.a");
        let mut age = 0;
        let mut write = |code, debug| {
            std::fs::write(&path, archive(code, debug)).expect("write");
            // Each write at a time of its own: one process trusts size and time.
            age += 1;
            let at = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(age);
            let file = std::fs::File::options()
                .write(true)
                .open(&path)
                .expect("open");
            file.set_modified(at).expect("set time");
        };
        write(b"code one", b"debug  1");
        let stripped = [runtime_fingerprint(&path, false).expect("fingerprint")];
        let kept = [runtime_fingerprint(&path, true).expect("fingerprint")];
        let link = |keeps| input_file_digest(&path, keeps).expect("digest");
        let (link_stripped, link_kept) = (link(false), link(true));
        assert_ne!(link_stripped, link_kept);

        write(b"code one", b"debug  2");
        assert_eq!(verify_runtime_files(&stripped), Ok(()));
        assert_eq!(link(false), link_stripped);
        assert_eq!(verify_runtime_files(&kept), Err(()));
        assert_ne!(link(true), link_kept);

        write(b"code two", b"debug  1");
        assert_eq!(verify_runtime_files(&stripped), Err(()));
        assert_ne!(link(false), link_stripped);
        assert_eq!(verify_runtime_files(&kept), Err(()));
        assert_ne!(link(true), link_kept);
    }

    /// The expression test above pins the two comparisons in isolation, but it
    /// never calls `probe()` — reverting the production call site to the buggy
    /// form leaves it green. This one drives the real decision path, so it is
    /// the one that actually guards the fix.
    ///
    /// Verified by sabotage: restoring
    /// `file_fingerprint_from_str(&manifest.perry_build_id.path)` at the call
    /// site turns this red while the expression test stays green.
    #[test]
    fn a_foreign_build_id_misses_at_the_probe() {
        let dir = tempfile::tempdir().expect("tempdir");
        let input = dir.path().join("in.ts");
        let output = dir.path().join("out.bin");
        let manifest_path = dir.path().join("manifest.json");
        std::fs::write(&input, b"export {}\n").expect("write input");
        std::fs::write(&output, b"binary").expect("write output");

        // A build id belonging to some other compiler: any real file that is
        // not this executable. It is unchanged on disk, which is precisely the
        // condition under which the old self-comparison passed.
        let foreign = file_fingerprint(
            &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"),
        )
        .expect("fingerprint the foreign build id");
        assert_ne!(
            foreign,
            current_perry_fingerprint().expect("fingerprint the running binary"),
            "precondition: the manifest must claim a DIFFERENT compiler"
        );

        let manifest = BuildCacheManifest {
            version: BUILD_CACHE_MANIFEST_VERSION,
            perry_version: env!("CARGO_PKG_VERSION").to_string(),
            perry_build_id: foreign,
            args_key: "args".to_string(),
            env: current_env(),
            input_path: absolute_identity(&input),
            output_path: absolute_identity(&output),
            target: "native".to_string(),
            compiled_features: Vec::new(),
            sources: Vec::new(),
            config_inputs: Vec::new(),
            answers: Vec::new(),
            runtime_inputs: Vec::new(),
            object_fingerprints: Vec::new(),
            native_modules: 0,
            js_modules: 0,
            output: file_fingerprint(&output).expect("fingerprint output"),
            sidecar_outputs: Vec::new(),
        };
        std::fs::write(
            &manifest_path,
            serde_json::to_string(&manifest).expect("serialize manifest"),
        )
        .expect("write manifest");

        let probe = BuildCacheProbe {
            args_key: "args".to_string(),
            manifest_path,
            cache_dir: dir.path().to_path_buf(),
            output_path: output,
            target_name: "native".to_string(),
            input_path: input,
            project_root: dir.path().to_path_buf(),
            cache_root: dir.path().to_path_buf(),
            eligible: Ok(()),
            started: std::time::SystemTime::now(),
            asked: BuildLog::open(),
        };

        let stats = probe.probe();
        assert!(!stats.hit, "a manifest from another compiler must not hit");
        assert_eq!(
            stats.reason, "perry-build-id",
            "must miss on the build id specifically, not incidentally on a later check"
        );
    }

    /// The other tests of this process ask too, and take away what they made:
    /// leave their questions out of the manifest at `path`.
    fn only_answers_below(root: &std::path::Path, path: &std::path::Path) {
        let text = std::fs::read_to_string(path).unwrap();
        let mut manifest: BuildCacheManifest = serde_json::from_str(&text).unwrap();
        manifest.answers.retain(|read| read.path.starts_with(root));
        std::fs::write(path, serde_json::to_string(&manifest).unwrap()).unwrap();
    }

    /// A build that looked for `import "./a"` and took `a.js`.
    struct Stored {
        dir: tempfile::TempDir,
        probe: BuildCacheProbe,
    }

    impl Stored {
        fn new() -> Self {
            let dir = tempfile::tempdir().expect("tempdir");
            let root = dir.path().canonicalize().expect("canonical tempdir");
            let [input, output] = ["main.ts", "out.bin"].map(|name| root.join(name));
            std::fs::write(&input, "import './a';").unwrap();
            std::fs::write(root.join("a.js"), "old").unwrap();
            std::fs::write(&output, "binary").unwrap();
            let probe = BuildCacheProbe {
                args_key: "args".to_string(),
                manifest_path: root.join("cache/manifest.json"),
                output_path: output.clone(),
                target_name: "native".to_string(),
                input_path: input.clone(),
                project_root: root.clone(),
                cache_root: root.clone(),
                cache_dir: root.join("cache"),
                eligible: Ok(()),
                // Whatever the test writes was there before.
                started: std::time::SystemTime::now() + std::time::Duration::from_secs(3600),
                asked: BuildLog::open(),
            };
            assert!(!root.join("cache").ask_is_dir());
            let mut ctx = CompilationContext::new(root.clone());
            for name in ["a.ts", "a.js"] {
                if root.join(name).ask_is_file() {
                    reads::read(root.join(name)).unwrap();
                    ctx.resolve_inputs.insert(root.join(name));
                }
            }
            assert!(!root.join("nearer/node_modules/x").ask_is_dir());
            ctx.resolve_inputs.insert(input);
            let mut stats = super::miss("manifest-missing");
            let rest = probe.write_manifest_after_success(
                &mut stats,
                &ctx,
                super::FinishedLink {
                    output_path: &output,
                    target: None,
                    compiled_features: &[],
                    object_fingerprints: &[],
                    runtime_inputs: &[],
                    keeps_debug_data: false,
                    failed_modules: 0,
                },
            );
            assert!(rest.is_ok());
            assert_eq!(stats.reason, "stored");
            only_answers_below(&root, &probe.manifest_path);
            let stored = Self { dir, probe };
            assert_eq!(stored.reason(), "manifest-match");
            stored
        }

        fn reason(&self) -> String {
            self.probe.probe().reason
        }

        fn path(&self, name: &str) -> std::path::PathBuf {
            self.dir.path().join(name)
        }
    }

    #[test]
    fn a_new_file_in_the_place_of_an_imported_one_misses() {
        let stored = Stored::new();
        std::fs::write(stored.path("beside.ts"), "").unwrap();
        assert_eq!(stored.reason(), "manifest-match", "nobody asked about it");
        std::fs::write(stored.path("a.ts"), "new").unwrap();
        assert_eq!(stored.reason(), "file-answer");
        std::fs::remove_file(stored.path("a.ts")).unwrap();
        assert_eq!(stored.reason(), "manifest-match");
        std::fs::create_dir_all(stored.path("nearer/node_modules/x")).unwrap();
        assert_eq!(stored.reason(), "file-answer");
    }

    #[test]
    fn a_text_is_kept_as_an_answer_only_where_no_fingerprint_has_it() {
        let stored = Stored::new();
        let manifest = std::fs::read_to_string(&stored.probe.manifest_path).unwrap();
        let manifest: BuildCacheManifest = serde_json::from_str(&manifest).unwrap();
        let root = stored.dir.path().canonicalize().unwrap();
        let mut answers = manifest.answers.iter();
        assert!(answers.any(|read| !read.path.exists()));
        assert!(answers.all(|read| read.ask != Ask::Bytes));

        let read = |text: &str| FileRead {
            ask: Ask::Bytes,
            path: root.join("a.js"),
            answer: Answer::Content(Sha256::digest(text).into()),
        };
        let kept = answers_beside(vec![read("old"), read("other")], manifest.sources.iter());
        assert_eq!(kept, [read("other")]);
    }

    #[test]
    fn binding_policy_switches_are_build_cache_inputs() {
        for name in [
            "PERRY_ALLOW_PERRY_FEATURES",
            "PERRY_REQUIRE_FAITHFUL_BINDINGS",
        ] {
            assert!(COMPILE_ENV_VARS.contains(&name), "missing {name}");
        }
    }
}
