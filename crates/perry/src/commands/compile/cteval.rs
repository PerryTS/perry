//! CTEVAL: the candidate set, the runner unit and the capture run.
//!
//! On by default in a normal build; `PERRY_CTEVAL=0` turns it off and
//! `PERRY_CTEVAL=1` asks for it explicitly (perry-codegen `cteval::Mode`). A
//! debug build runs it only when asked ([`requested`]). `start` installs the
//! codegen collector for a plain host program (no Worker, no top-level await,
//! no `--target`, Linux x86_64 glibc, the runner archives installed). After
//! codegen, `runner_object` solves the candidate set (perry-codegen
//! `cteval`), writes the verdicts (`<exe>.cteval.tsv`) and the runner object
//! the link adds. After the link, `run` runs the program with
//! `PERRY_CTEVAL_OUT`: the runner runs the candidate inits, images their
//! module values and exits. An explicit build prints the summary on stderr
//! and writes the reports beside the executable; a default build is quiet
//! and keeps them in the link's object directory.

// The compiler reads the image the runner wrote, in the runtime's own format.
#[allow(dead_code)]
#[path = "../../../../perry-runtime/src/snap_image/format.rs"]
mod format;
#[allow(dead_code)]
#[path = "../../../../perry-runtime/src/snap_image/format_read.rs"]
mod format_read;

use super::CompilationContext;
use anyhow::{Context, Result};
use perry_codegen::codegen::cteval::{self, Collector};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) struct Session {
    collector: Arc<Collector>,
    _scope: cteval::Scope,
    /// `PERRY_CTEVAL` set to on: summary on stderr, reports beside the
    /// executable, a missing runner archive is an error.
    explicit: bool,
}

/// The longest a runner may take. A candidate init is pure, so one that runs
/// longer than this would also hold up every start of the program; the
/// compile then links the program without an image (it stays correct).
const RUNNER_LIMIT: std::time::Duration = std::time::Duration::from_secs(120);

/// `<name><suffix>` of a runner's runtime archive: `libperry_runtime.a` ->
/// `libperry_runtime_cteval.a` (also the `_instr` variants).
fn runner_archive(archive: &Path) -> Result<PathBuf> {
    let name = archive
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let (stem, ext) = name
        .rsplit_once('.')
        .with_context(|| format!("runtime archive with no extension: {}", archive.display()))?;
    Ok(archive.with_file_name(format!("{stem}_cteval.{ext}")))
}

/// The runner archive this installation lacks, if it lacks one: the runner
/// links `<runtime>_cteval` and `<stdlib>_cteval` beside the archives the
/// program links (`scripts/build/cteval_runtime.sh`, shipped by the Linux
/// x86_64 release packages).
fn missing_runner_archive() -> Option<String> {
    let runtime = match super::find_runtime_library(None) {
        Ok(r) => r,
        // The link reports a missing runtime itself.
        Err(_) => return Some("libperry_runtime.a".to_owned()),
    };
    std::iter::once(runtime)
        .chain(super::find_stdlib_library(None))
        .filter_map(|a| runner_archive(&a).ok())
        .find(|r| !r.is_file())
        .map(|r| r.display().to_string())
}

/// What the program may do that starts another agent. The image's program
/// cells are the primary agent's module values (perry-runtime
/// `value::addr_class::program_image`): another agent must evaluate its
/// modules itself and never reach them, so CTEVAL images only a program that
/// starts no agent.
///
/// Rule: CTEVAL is off unless the program's shape proves that no agent can
/// start. An agent starts only through worker_threads or perry/thread. A
/// program reaches worker_threads either by naming it (an import, a literal
/// anywhere after constant folding, a `new Worker`, a worker URL entry:
/// `worker`) or by resolving a builtin from a run-time string. The second
/// needs a loader, and every loader is one of: a dynamic `import()` or
/// `require()` whose specifier is not a literal resolved at compile time,
/// `process.getBuiltinModule`, the `node:module` loader (`createRequire`,
/// `module.require`, `require` or `module` as a value), dynamic code (`eval`,
/// `Function`, also reached through a constructor by value), or an addon
/// that reaches the world. A loader can also be fetched without naming it,
/// through an object that holds one: the process object, the global object
/// or `import.meta` used as a value or read by a run-time key. The facts that
/// flag these (`dynamic_imports::may_register_loader_hooks`) are computed
/// over the lowered HIR of every module, and each flags the whole class of
/// expression, not a list of known call names: an expression the walk cannot
/// prove closed counts as "may".
/// Soundness: with all three fields false there is no expression that can
/// produce a worker_threads or perry/thread value, so no second agent exists
/// at run time and no agent other than the primary can read a program cell.
/// The runtime backstops the static fact: a program compiled without worker
/// entries refuses `new Worker` (ERR_WORKER_NOT_COMPILED).
pub(super) struct AgentReach {
    /// `new Worker`, a worker URL entry or any literal naming worker_threads.
    pub(super) worker: bool,
    /// `perry/thread` spawn / parallelMap / parallelFilter.
    pub(super) thread_agents: bool,
    /// The program may resolve a builtin module by a run-time name, so it may
    /// reach worker_threads without naming it: a computed `import()` or
    /// `require()`, `process.getBuiltinModule`, the process or global object
    /// or the `node:module` loader held as a value (a ⊤ callee can be any of
    /// them), dynamic code, an addon that reaches the world
    /// (`dynamic_imports::may_register_loader_hooks`).
    pub(super) builtins_by_runtime_name: bool,
}

impl AgentReach {
    /// Why CTEVAL must stay off, if it must.
    pub(super) fn off_reason(&self) -> Option<&'static str> {
        [
            (self.worker, "the program has a Worker"),
            (self.thread_agents, "the program starts perry/thread agents"),
            (
                self.builtins_by_runtime_name,
                "the program may resolve a builtin module by a run-time name (it may reach a Worker)",
            ),
        ]
        .into_iter()
        .find_map(|(on, why)| on.then_some(why))
    }
}

/// Whether this compile asks for CTEVAL, and if so whether explicitly.
///
/// The image only moves the work of a module init from every start of the
/// program into the compile: the init computes the same values without it. It
/// costs a second link, a run of the program and, because the candidate set
/// comes from each module's codegen, the object cache. A debug build is made
/// for the time to the next start, so it runs CTEVAL only on request.
fn requested(mode: cteval::Mode, debug_build: bool) -> Option<bool> {
    match mode {
        cteval::Mode::Explicit => Some(true),
        cteval::Mode::Default if !debug_build => Some(false),
        cteval::Mode::Default | cteval::Mode::Off => None,
    }
}

pub(super) fn start(
    ctx: &CompilationContext,
    target: Option<&str>,
    agents: AgentReach,
    output_is_executable: bool,
) -> Result<Option<Session>> {
    let Some(explicit) = requested(cteval::mode(), super::bootstrap::is_debug_build()) else {
        return Ok(None);
    };
    if let Some(why) = agents.off_reason() {
        if explicit {
            eprintln!("[cteval] off: {why}");
        }
        return Ok(None);
    }
    let tla = ctx.native_modules.values().any(|m| m.has_top_level_await);
    let host = cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    ));
    let off = [
        (tla, "the program has top-level await"),
        (target.is_some(), "a --target build"),
        (!host, "the host is not Linux x86_64 glibc"),
        (!output_is_executable, "the output is not an executable"),
        (
            ctx.needs_geisterhand,
            "the program links the geisterhand runtime",
        ),
    ];
    if let Some((_, why)) = off.iter().find(|(on, _)| *on) {
        if explicit {
            eprintln!("[cteval] off: {why}");
        }
        return Ok(None);
    }
    // A default build of an installation without the runner archives
    // compiles the program as with PERRY_CTEVAL=0 and says so; an explicit
    // one fails at the runner link (`runner_libs`).
    if !explicit {
        if let Some(missing) = missing_runner_archive() {
            eprintln!(
                "perry: CTEVAL off: the runner archive {missing} is not installed \
                 (build it with scripts/build/cteval_runtime.sh; PERRY_CTEVAL=0 turns CTEVAL off)"
            );
            return Ok(None);
        }
    }
    let collector = Arc::new(Collector::default());
    let scope = cteval::install(Arc::clone(&collector))?;
    Ok(Some(Session {
        collector,
        _scope: scope,
        explicit,
    }))
}

impl Session {
    /// The runner link's arguments: every `dispatch` entry wrapped with the
    /// runtime's gate (`__wrap_<entry>`, runtime `cteval_gate.rs`).
    pub(super) fn wrap_args(&self) -> String {
        // Sabotage switch for the gate's tests only: no wrappers, no gate.
        if std::env::var_os("PERRY_CTEVAL_NO_GATE").is_some() {
            eprintln!("[cteval] PERRY_CTEVAL_NO_GATE: the runner links without the dispatch gate");
            return String::new();
        }
        cteval::dispatch_entries()
            .iter()
            .map(|e| format!("-Wl,--wrap={e}"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The archives the runner links in place of the program's `runtime` and
    /// `stdlib`: the same archives built as the runner's runtime
    /// (`<name>_cteval.a` beside each, `scripts/build/cteval_runtime.sh`),
    /// whose call funnels check every callee a candidate init's runtime code
    /// calls. The program's own link keeps the ordinary archives, which have
    /// no check. A missing runner archive is an error: the runner never runs
    /// without its checks.
    pub(super) fn runner_libs(
        &self,
        runtime: &Path,
        stdlib: Option<&PathBuf>,
    ) -> Result<(PathBuf, Option<PathBuf>)> {
        // Sabotage switch for the gate's tests only: the runner links the
        // program's archives, with no funnel check.
        if std::env::var_os("PERRY_CTEVAL_NO_GATE").is_some() {
            eprintln!(
                "[cteval] PERRY_CTEVAL_NO_GATE: the runner links the program's runtime archives"
            );
            return Ok((runtime.to_path_buf(), stdlib.cloned()));
        }
        let runner = |archive: &Path| -> Result<PathBuf> {
            let path = runner_archive(archive)?;
            anyhow::ensure!(
                path.is_file(),
                "CTEVAL: the runner's runtime archive {} is missing. Build it with \
                 scripts/build/cteval_runtime.sh from the perry workspace (with \
                 PERRY_RUNTIME_INSTRUMENTS=1 for an instrumented compile), or set PERRY_CTEVAL=0.",
                path.display()
            );
            Ok(path)
        };
        let runtime = runner(runtime)?;
        super::runtime_compat::ensure_runtime_library_compatible(&runtime)?;
        let stdlib = stdlib.map(|s| runner(s)).transpose()?;
        Ok((runtime, stdlib))
    }

    /// An explicit build: the summary goes to stderr.
    pub(super) fn explicit(&self) -> bool {
        self.explicit
    }

    /// Where report `<exe><suffix>` goes: beside the executable for an
    /// explicit build, in the link's object directory `dir` otherwise.
    fn report(&self, exe: &Path, dir: &Path, suffix: &str) -> PathBuf {
        if self.explicit {
            return PathBuf::from(format!("{}{suffix}", exe.display()));
        }
        let name = exe
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        dir.join(format!("{name}{suffix}"))
    }

    /// Solves the candidate set and writes the runner object into `dir`.
    pub(super) fn runner_object(&self, dir: &Path, exe: &Path) -> Result<PathBuf> {
        let started = std::time::Instant::now();
        let units = self.collector.units();
        let verdicts = cteval::solve(&units, &cteval::declared);
        let order = cteval::ordered(&units, &verdicts);
        let tsv = self.report(exe, dir, ".cteval.tsv");
        let mut out = std::io::BufWriter::new(std::fs::File::create(&tsv)?);
        writeln!(out, "module\tcandidate\treason\tentries\tdeps")?;
        for v in &verdicts {
            writeln!(
                out,
                "{}\t{}\t{}\t{}\t{}",
                v.prefix,
                if v.candidate { "yes" } else { "no" },
                v.reason,
                v.entries.len(),
                v.deps.join(",")
            )?;
        }
        out.flush()?;
        if self.explicit {
            eprintln!(
                "[cteval] {} of {} modules are candidates, solved in {} ms (verdicts: {})",
                order.len(),
                verdicts.len(),
                started.elapsed().as_millis(),
                tsv.display()
            );
        }
        let bytes = cteval::runner_object(&units, &order, None)?;
        let path = dir.join("_perry_cteval_runner.o");
        std::fs::write(&path, bytes).with_context(|| format!("write {}", path.display()))?;
        Ok(path)
    }

    /// Runs the linked program to the cut, prints the image summary and
    /// writes the image unit's object into `dir` when a module is imaged.
    pub(super) fn run(&self, exe: &Path, dir: &Path) -> Result<Option<PathBuf>> {
        // A bare relative name would be looked up in PATH.
        let exe =
            &std::path::absolute(exe).with_context(|| format!("resolve {}", exe.display()))?;
        let out = std::path::absolute(self.report(exe, dir, ".cteval"))?;
        let _ = std::fs::remove_file(&out);
        let started = std::time::Instant::now();
        let mut child = std::process::Command::new(exe)
            .env("PERRY_CTEVAL_OUT", &out)
            .stdin(std::process::Stdio::null())
            .spawn()
            .with_context(|| format!("run {}", exe.display()))?;
        let st = loop {
            if let Some(st) = child
                .try_wait()
                .with_context(|| format!("wait for {}", exe.display()))?
            {
                break st;
            }
            if started.elapsed() > RUNNER_LIMIT {
                let _ = child.kill();
                let _ = child.wait();
                eprintln!(
                    "perry: CTEVAL runner stopped after {} s: the program is linked without an image",
                    RUNNER_LIMIT.as_secs()
                );
                return Ok(None);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        let ms = started.elapsed().as_millis();
        if !st.success() {
            eprintln!(
                "perry: CTEVAL runner failed ({st}) after {ms} ms: the program is linked without an image"
            );
            return Ok(None);
        }
        if !out.is_file() {
            eprintln!(
                "perry: CTEVAL runner wrote no image: the program is linked without an image"
            );
            return Ok(None);
        }
        let txt = PathBuf::from(format!("{}.txt", out.display()));
        let text = std::fs::read_to_string(&txt).unwrap_or_default();
        let head = text.lines().next().unwrap_or("");
        let imaged: Vec<&str> = text
            .lines()
            .filter(|l| l.starts_with("module\t") && l.ends_with("\timaged"))
            .filter_map(|l| l.split('\t').nth(1))
            .collect();
        if self.explicit {
            eprintln!(
                "[cteval] runner {ms} ms; {head}; captured clean {}",
                imaged.len()
            );
        }
        let img = format_read::decode(
            &std::fs::read(&out).with_context(|| format!("read {}", out.display()))?,
        )
        .map_err(|e| anyhow::anyhow!("cteval image {}: {e}", out.display()))?;
        // The inits that tripped (the dispatch gate) or threw keep their
        // normal init.
        let trips: BTreeMap<String, String> =
            std::fs::read_to_string(format!("{}.trips", out.display()))
                .with_context(|| format!("read {}.trips", out.display()))?
                .lines()
                .filter_map(|l| l.split_once('\t'))
                .map(|(m, why)| (m.to_owned(), why.to_owned()))
                .collect();
        if self.explicit && !trips.is_empty() {
            eprintln!(
                "[cteval] {} candidate inits tripped at run time",
                trips.len()
            );
        }
        let units = self.collector.units();
        let verdicts = cteval::solve(&units, &cteval::declared);
        let order = cteval::ordered(&units, &verdicts);
        let plan = plan(
            &img,
            &cteval::runner_roots(&units, &order),
            &verdicts,
            &order,
            &trips,
            exe,
        )?;
        let rep = self.report(exe, dir, ".cteval.image.tsv");
        let mut w = std::io::BufWriter::new(std::fs::File::create(&rep)?);
        writeln!(w, "module\tstatus\tcells\tbytes")?;
        for (m, s, c, b) in &plan.report {
            writeln!(w, "{m}\t{s}\t{c}\t{b}")?;
        }
        w.flush()?;
        let bytes: usize = plan.cells.iter().map(|c| c.bytes.len()).sum();
        if self.explicit {
            eprintln!(
                "[cteval] imaged {} of {} candidates: {} cells, {} bytes ({})",
                plan.modules.len(),
                order.len(),
                plan.cells.len(),
                bytes,
                rep.display()
            );
        }
        if plan.modules.is_empty() {
            return Ok(None);
        }
        let emit = std::time::Instant::now();
        let obj = cteval::image_object(&plan.cells, &plan.modules, None)?;
        let path = dir.join("_perry_cteval_image.o");
        std::fs::write(&path, obj).with_context(|| format!("write {}", path.display()))?;
        if self.explicit {
            eprintln!(
                "[cteval] image read and plan {} ms, image object {} ms",
                (emit - started).as_millis().saturating_sub(ms),
                emit.elapsed().as_millis()
            );
        }
        Ok(Some(path))
    }
}

/// The image of one CTEVAL run, read back: which modules are imaged, and the
/// cells and module-global words the image unit carries.
struct Plan {
    cells: Vec<cteval::ImageCell>,
    modules: Vec<cteval::ImagedModule>,
    /// (prefix, status, cells, bytes) for every candidate.
    report: Vec<(String, String, usize, usize)>,
}

/// Defined global symbols of a linked binary: (address, size, name), sorted.
fn global_symbols(exe: &Path) -> Result<(u64, Vec<(u64, u64, String)>)> {
    let out = std::process::Command::new("nm")
        .args(["--defined-only", "-S", "-n"])
        .arg(exe)
        .output()
        .with_context(|| format!("nm {}", exe.display()))?;
    let mut start = None;
    let mut syms = Vec::new();
    for l in String::from_utf8_lossy(&out.stdout).lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        let (addr, size, ty, name) = match f.as_slice() {
            [a, s, t, n] => (*a, Some(*s), *t, *n),
            [a, t, n] => (*a, None, *t, *n),
            _ => continue,
        };
        let Ok(addr) = u64::from_str_radix(addr, 16) else {
            continue;
        };
        if name == "__executable_start" {
            start = Some(addr);
        }
        let global = ty.chars().next().is_some_and(|c| c.is_ascii_uppercase());
        if let (true, Some(size)) = (global, size.and_then(|s| u64::from_str_radix(s, 16).ok())) {
            if size > 0 {
                syms.push((addr, size, name.to_owned()));
            }
        }
    }
    let start = start.context("the runner binary has no __executable_start")?;
    syms.sort();
    Ok((start, syms))
}

/// The word an image value becomes in the image unit, or why it has none.
fn image_word(
    v: &format::Val,
    exe: &mut dyn FnMut(u64) -> Option<(String, u64)>,
) -> std::result::Result<cteval::ImageWord, String> {
    use cteval::ImageWord;
    use format::Val;
    let tag = |hi: u16, bare: bool| if bare { 0 } else { u64::from(hi) << 48 };
    Ok(match v {
        Val::Scalar(b) => ImageWord::Bits(*b),
        Val::Cell { hi, bare, index } => ImageWord::Cell {
            index: *index,
            tag: tag(*hi, *bare),
        },
        Val::Ext {
            hi,
            bare,
            region,
            off,
        } => {
            let (symbol, offset) = match *region {
                format::REGION_STRINGS => ("__start_perry_strings".to_owned(), *off),
                format::REGION_LAYOUTS => ("__start_perry_layouts".to_owned(), *off),
                format::REGION_ATOMS => ("__start_perry_atoms".to_owned(), *off),
                format::REGION_EXE => exe(*off).ok_or_else(|| format!("ext-unnamed@{off:#x}"))?,
                r => return Err(format!("ext-region{r}")),
            };
            ImageWord::Symbol {
                symbol,
                offset,
                tag: tag(*hi, *bare),
            }
        }
        Val::Opaque(_) => return Err("opaque".into()),
        Val::Sym(_) => return Err("symbol-space".into()),
        Val::Derived(k) => return Err(format!("derived{k}")),
    })
}

/// Reads the image back and decides the imaged modules.
///
/// A candidate is imaged when every root word and every word of every cell
/// its roots reach has a form in the binary, and no stop names one of those
/// cells. Imaging is closed both ways over imports among candidates: a module
/// whose candidate import is not imaged is not imaged (its image would hold a
/// copy of a value the import makes again), and neither is a module that a
/// not-imaged candidate imports (the runner ran that importer before the cut,
/// so the image would hold the importer's writes, which it makes again).
fn plan(
    img: &format::Image,
    roots: &[(String, String)],
    verdicts: &[cteval::Verdict],
    order: &[String],
    trips: &BTreeMap<String, String>,
    exe: &Path,
) -> Result<Plan> {
    use format::Val;
    let mut vals: Vec<Option<Val>> = vec![None; roots.len()];
    for w in &img.words {
        if let Some(slot) = vals.get_mut(w.off as usize) {
            *slot = Some(w.val.clone());
        }
    }
    let mut syms: Option<(u64, Vec<(u64, u64, String)>)> = None;
    let mut sym_err: Option<String> = None;
    let mut exe_name = |off: u64| -> Option<(String, u64)> {
        if syms.is_none() && sym_err.is_none() {
            match global_symbols(exe) {
                Ok(s) => syms = Some(s),
                Err(e) => sym_err = Some(e.to_string()),
            }
        }
        let (start, list) = syms.as_ref()?;
        let a = start + off;
        let i = list.partition_point(|s| s.0 <= a);
        let (base, size, name) = list.get(i.checked_sub(1)?)?;
        (a < base + size).then(|| (name.clone(), a - base))
    };
    let stopped: std::collections::BTreeSet<u32> = img.stops.iter().map(|s| s.cell).collect();
    // Per candidate: its root indexes, the cells they reach, and why not.
    let mut reach: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let mut why: BTreeMap<String, String> = BTreeMap::new();
    let mut words: BTreeMap<String, Vec<(String, cteval::ImageWord)>> = BTreeMap::new();
    let mut cell_words: BTreeMap<u32, Vec<(u32, cteval::ImageWord)>> = BTreeMap::new();
    for m in order {
        let mut bad: Vec<String> = Vec::new();
        let mut seen: std::collections::BTreeSet<u32> = Default::default();
        let mut work: Vec<u32> = Vec::new();
        let mut globals = Vec::new();
        for (i, (p, g)) in roots.iter().enumerate() {
            if p != m {
                continue;
            }
            match vals[i].as_ref().map(|v| (v, image_word(v, &mut exe_name))) {
                Some((v, Ok(w))) => {
                    if let Val::Cell { index, .. } = v {
                        if seen.insert(*index) {
                            work.push(*index);
                        }
                    }
                    globals.push((g.clone(), w));
                }
                Some((_, Err(e))) => bad.push(format!("root:{e}")),
                None => bad.push("root:missing".into()),
            }
        }
        while let Some(c) = work.pop() {
            if stopped.contains(&c) {
                let k = img.stops.iter().find(|s| s.cell == c).map_or(0, |s| s.kind);
                bad.push(format!("stop{k}@{c}"));
                continue;
            }
            let Some(cell) = img.cells.get(c as usize) else {
                bad.push(format!("cell{c}?"));
                continue;
            };
            let mut ws = Vec::new();
            for (off, v) in &cell.slots {
                match image_word(v, &mut exe_name) {
                    Ok(w) => {
                        if let Val::Cell { index, .. } = v {
                            if seen.insert(*index) {
                                work.push(*index);
                            }
                        }
                        ws.push((*off, w));
                    }
                    Err(e) => bad.push(format!("{e}@{c}+{off}")),
                }
            }
            cell_words.insert(c, ws);
        }
        if let Some(t) = trips.get(m) {
            // The report keeps one line per module: no tabs or commas in the reason.
            let t: String = t.chars().take(160).collect();
            bad.push(format!("trip:{}", t.replace(['\t', ','], " ")));
        }
        bad.sort();
        bad.dedup();
        bad.truncate(6);
        why.insert(m.clone(), bad.join(","));
        reach.insert(m.clone(), seen.into_iter().collect());
        words.insert(m.clone(), globals);
    }
    if let Some(e) = sym_err {
        eprintln!("[cteval] no symbols of the runner binary: {e}");
    }
    // Closure over imports among candidates, both ways.
    let deps: BTreeMap<&str, &[String]> = verdicts
        .iter()
        .filter(|v| v.candidate)
        .map(|v| (v.prefix.as_str(), v.deps.as_slice()))
        .collect();
    loop {
        let ok = |m: &str, why: &BTreeMap<String, String>| why.get(m).is_some_and(|w| w.is_empty());
        let mut change: Vec<(String, String)> = Vec::new();
        for m in order {
            if !ok(m, &why) {
                for d in deps.get(m.as_str()).copied().unwrap_or(&[]) {
                    if ok(d, &why) {
                        change.push((d.clone(), format!("importer:{m}")));
                    }
                }
                continue;
            }
            for d in deps.get(m.as_str()).copied().unwrap_or(&[]) {
                if !ok(d, &why) {
                    change.push((m.clone(), format!("import:{d}")));
                }
            }
        }
        if change.is_empty() {
            break;
        }
        for (m, w) in change {
            why.insert(m, w);
        }
    }
    let mut owner: BTreeMap<u32, String> = BTreeMap::new();
    let mut modules = Vec::new();
    let mut report = Vec::new();
    for m in order {
        let cells = &reach[m];
        let bytes: usize = cells
            .iter()
            .map(|&c| img.cells.get(c as usize).map_or(0, |c| c.size as usize))
            .sum();
        let w = &why[m];
        report.push((
            m.clone(),
            if w.is_empty() {
                "imaged".to_owned()
            } else {
                format!("not-imaged {w}")
            },
            cells.len(),
            bytes,
        ));
        if w.is_empty() {
            for &c in cells {
                owner.entry(c).or_insert_with(|| m.clone());
            }
            modules.push(cteval::ImagedModule {
                prefix: m.clone(),
                globals: words.remove(m).unwrap_or_default(),
            });
        }
    }
    let cells = owner
        .into_iter()
        .map(|(c, module)| {
            let cell = &img.cells[c as usize];
            cteval::ImageCell {
                index: c,
                obj_type: cell.obj_type,
                reserved: cell.reserved,
                bytes: cell.bytes.clone(),
                slots: cell_words.remove(&c).unwrap_or_default(),
                module,
            }
        })
        .collect();
    Ok(Plan {
        cells,
        modules,
        report,
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_debug_build_runs_cteval_only_on_request() {
        use cteval::Mode::{Default, Explicit, Off};
        assert_eq!(requested(Default, false), Some(false));
        assert_eq!(requested(Default, true), None);
        for debug_build in [false, true] {
            assert_eq!(requested(Explicit, debug_build), Some(true));
            assert_eq!(requested(Off, debug_build), None);
        }
    }

    /// A program that ends without running the runner leaves no image file:
    /// the compile goes on without an image.
    #[test]
    fn a_runner_that_writes_no_file_gives_no_image() {
        let dir = tempfile::tempdir().expect("tempdir");
        let session = Session {
            collector: Arc::default(),
            _scope: cteval::Scope,
            explicit: false,
        };
        let image = session.run(Path::new("/usr/bin/true"), dir.path());
        assert!(image.expect("no error").is_none());
    }
}
