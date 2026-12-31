use anyhow::{Result, bail};
use clap::{Parser, Subcommand};
use perry_gc_effects::{Classification, Mode, SEEDS, analyze, load_rules, workspace_root};
use std::path::PathBuf;

#[derive(Parser)]
#[command(about = "Derive GC and unwind effects from runtime machine code")]
struct Cli {
    #[arg(long, global = true)]
    rules: Option<PathBuf>,
    #[arg(long, global = true)]
    root: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Native throw origins and one shortest open witness per exported entry.
    ThrowCensus {
        #[arg(long)]
        out: PathBuf,
        #[arg(long = "archive", required = true)]
        archives: Vec<PathBuf>,
    },
    Generate {
        #[arg(long)]
        target: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 1000)]
        min_symbols: usize,
        #[arg(required = true)]
        archives: Vec<PathBuf>,
    },
    /// Write `<runtime archive>.gc-effects` beside every runtime archive in a
    /// directory: the runtime alone, and the runtime with its stdlib.
    Sidecars {
        /// Override the `<os>-<arch>` label detected from the archives.
        #[arg(long)]
        target: Option<String>,
        #[arg(long, default_value_t = 1000)]
        min_symbols: usize,
        lib_dir: PathBuf,
    },
    Why {
        #[arg(long = "archive", required = true)]
        archives: Vec<PathBuf>,
        #[arg(required = true)]
        symbols: Vec<String>,
    },
    /// Check that every realm native whose body can reach a byte-cell birth
    /// is an entry of the typed-array family or declares the birth
    /// (`family_reach`'s "never" rests on it); print the census.
    Births {
        #[arg(long)]
        manifest: PathBuf,
        /// Replace the built-in rules (`scripts/gc_call_effects/byte_cell_births.txt`).
        #[arg(long = "birth-rules")]
        birth_rules: Option<PathBuf>,
        /// Per-native census TSV.
        #[arg(long)]
        census: Option<PathBuf>,
        /// The functions that can reach a birth and have no caller in the
        /// graph, one per line with their kind.
        #[arg(long)]
        roots: Option<PathBuf>,
        /// Fail when a native or a pointer-reached function is not covered
        /// (the gate of the link decision). Without it the check is a
        /// census: it prints the list and fails only for a vacuous rule.
        #[arg(long)]
        strict: bool,
        /// `Realm.path`: read this native as declaring nothing and being of
        /// no family (sabotage runs: the check must then fail for it).
        #[arg(long = "undeclare")]
        undeclared: Vec<String>,
        /// `Realm.path`: prove that the check can fail. After it passed, run
        /// it again on the same graph with this native undeclared; the
        /// native must then fail, or this run does.
        #[arg(long = "must-fail-undeclared")]
        must_fail_undeclared: Vec<String>,
        /// The pattern of an `in-hand` rule: the same proof with that cut
        /// removed; a native must then fail.
        #[arg(long = "must-fail-without-cut")]
        must_fail_without_cut: Vec<String>,
        /// A function of the runtime: the same proof with a birth placed in
        /// it. For a job, a reaction or a callback that no native calls.
        #[arg(long = "must-fail-with-birth")]
        must_fail_with_birth: Vec<String>,
        /// `<function>=<slot>`: the same proof with this function as one more
        /// reader of a slot that a `slot` line names.
        #[arg(long = "must-fail-with-slot-reader")]
        must_fail_with_slot_reader: Vec<String>,
        #[arg(long = "archive", required = true)]
        archives: Vec<PathBuf>,
    },
    /// R-HELD (ii): every realm body that can run a dispatch helper
    /// (`realm_decl! { dispatch = { .. } }`) declares a call of its keys.
    Held {
        #[arg(long)]
        manifest: PathBuf,
        /// `Realm.path`: read this declaration as stating no effects
        /// (sabotage runs: the check must then fail for it).
        #[arg(long = "undeclare")]
        undeclared: Vec<String>,
        #[arg(long = "archive", required = true)]
        archives: Vec<PathBuf>,
    },
    /// Check the effect declarations of realm natives (`realm-v1.json`)
    /// against the call graph; print the census of all realm natives.
    Effects {
        #[arg(long)]
        manifest: PathBuf,
        /// Per-native census TSV.
        #[arg(long)]
        census: Option<PathBuf>,
        /// `Realm.path={ effects }`: replace one declaration (sabotage runs).
        #[arg(long = "override")]
        overrides: Vec<String>,
        #[arg(long = "archive", required = true)]
        archives: Vec<PathBuf>,
    },
}
fn stats(res: &Classification) {
    let s = &res.stats;
    let mut classes = std::collections::BTreeMap::new();
    let mut throws = std::collections::BTreeMap::new();
    for e in res.table.values() {
        *classes.entry(e.class.to_string()).or_insert(0) += 1;
        *throws.entry(e.throws_name()).or_insert(0) += 1;
    }
    eprintln!(
        "[gc-call-effects] nodes={} edges={} indirect_call_nodes={} indirect_jump_nodes={} exempted_indirect={} trusted_indirect={} local_key={} named_seeds={:?}",
        s.nodes,
        s.edges,
        s.indirect_call_nodes,
        s.indirect_jump_nodes,
        s.exempted_indirect_nodes,
        s.trusted_indirect_nodes,
        s.local_key_nodes,
        s.named_seed_nodes
    );
    eprintln!(
        "[gc-call-effects] classes={classes:?} throws={throws:?} unresolved_externs={} shadowed_demoted={}",
        s.unresolved_externs.len(),
        s.shadowed_demoted.len()
    );
    if !s.unused_exemptions.is_empty() {
        eprintln!(
            "[gc-call-effects] exemptions unused on this target:\n  {}",
            s.unused_exemptions.join("\n  ")
        );
    }
}
fn run() -> Result<()> {
    let cli = Cli::parse();
    let root = cli.root.unwrap_or_else(workspace_root);
    let text = cli
        .rules
        .as_ref()
        .map(std::fs::read_to_string)
        .transpose()?
        .unwrap_or_else(|| SEEDS.into());
    let rules = load_rules(&text)?;
    match cli.command {
        Command::ThrowCensus { out, archives } => {
            perry_gc_effects::census::write(&root, &archives, &out)?
        }
        Command::Generate {
            target,
            out,
            min_symbols,
            archives,
        } => {
            let (_, res) = analyze(&archives, &rules, &root)?;
            stats(&res);
            if res.table.len() < min_symbols {
                bail!(
                    "only {} exported symbols (< {min_symbols})",
                    res.table.len()
                );
            }
            perry_gc_effects::write_table(&res.table, &target, &archives, &out)?;
            eprintln!(
                "[gc-call-effects] wrote {} ({} symbols)",
                out.display(),
                res.table.len()
            );
        }
        Command::Sidecars {
            target,
            min_symbols,
            lib_dir,
        } => {
            // The archive key must describe exactly what the linker reads.
            if matches!(
                lib_dir.file_name().and_then(|s| s.to_str()),
                Some("release" | "prod" | "dist")
            ) {
                perry_gc_effects::callsite_cfi::compact_archives(&lib_dir)?;
            }
            let commit = std::process::Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(["rev-parse", "--short=12", "HEAD"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
                .unwrap_or_else(|| "unknown".into());
            let analyzer = format!("{} {commit}", env!("CARGO_PKG_VERSION"));
            let t = std::time::Instant::now();
            let sidecars = perry_gc_effects::sidecar::produce(
                &lib_dir,
                &rules,
                &root,
                &analyzer,
                target.as_deref(),
                min_symbols,
                &|name, res, secs| {
                    eprintln!("[gc-call-effects] {name}: {secs:.1}s");
                    stats(res);
                },
            )?;
            perry_gc_effects::sidecar::write_sidecars(&sidecars)?;
            for (path, s) in &sidecars {
                eprintln!(
                    "[gc-call-effects] wrote {} ({} combinations)",
                    path.display(),
                    s.combinations.len()
                );
            }
            eprintln!(
                "[gc-call-effects] sidecars: {:.1}s total",
                t.elapsed().as_secs_f64()
            );
        }
        Command::Effects {
            manifest,
            census,
            overrides,
            archives,
        } => {
            let (g, res) = analyze(&archives, &rules, &root)?;
            let mut natives =
                perry_gc_effects::effects::natives(&std::fs::read_to_string(&manifest)?)?;
            for o in &overrides {
                let (name, text) = o
                    .split_once('=')
                    .ok_or_else(|| anyhow::anyhow!("--override wants Realm.path={{ effects }}"))?;
                let json = perry_runtime_manifest::realm_source::effects::parse_text(text)
                    .map_err(|e| anyhow::anyhow!("--override {name}: {e}"))?;
                let effects: Vec<perry_gc_effects::effects::realm_effect::RealmEffect> =
                    serde_json::from_str(&json)?;
                let mut hit = false;
                for n in natives.iter_mut().filter(|n| n.name == name) {
                    n.effects = effects.clone();
                    hit = true;
                }
                if !hit {
                    bail!("--override {name}: no such realm native");
                }
            }
            let report = perry_gc_effects::effects::check(&g, &res.effect_reach, &natives)?;
            if let Some(path) = census {
                std::fs::write(path, &report.census)?;
            }
            for line in &report.lines {
                println!("{line}");
            }
            if report.failures != 0 {
                bail!(
                    "{} effect declaration(s) contradict the call graph",
                    report.failures
                );
            }
        }
        Command::Held {
            manifest,
            undeclared,
            archives,
        } => {
            let (g, res) = analyze(&archives, &rules, &root)?;
            let report = perry_gc_effects::held::check(
                &g,
                &res.indirect_pred,
                &res.effect_reach.js_cut,
                &std::fs::read_to_string(&manifest)?,
                &undeclared,
            )?;
            for line in &report.lines {
                println!("{line}");
            }
            if report.failures != 0 {
                bail!(
                    "{} realm bod(ies) run held state's members without declaring the call",
                    report.failures
                );
            }
        }
        Command::Births {
            manifest,
            birth_rules,
            census,
            roots,
            strict,
            undeclared,
            must_fail_undeclared,
            must_fail_without_cut,
            must_fail_with_birth,
            must_fail_with_slot_reader,
            archives,
        } => {
            let (mut g, res) = analyze(&archives, &rules, &root)?;
            let text = std::fs::read_to_string(&manifest)?;
            let natives = perry_gc_effects::births::bodies(&text)?;
            let births = perry_gc_effects::births::declared_births(&text)?;
            let birth_text = birth_rules
                .as_ref()
                .map(std::fs::read_to_string)
                .transpose()?
                .unwrap_or_else(|| perry_gc_effects::births::RULES.into());
            let mut birth_rules = load_rules(&birth_text)?;
            for name in undeclared.iter().chain(&must_fail_undeclared) {
                if !natives.iter().any(|n| &n.name == name) {
                    bail!("--undeclare {name}: no such realm native");
                }
            }
            let report = perry_gc_effects::births::check(
                &g,
                &res.indirect_pred,
                &birth_rules,
                &natives,
                &births,
                &undeclared,
            )?;
            if let Some(path) = census {
                std::fs::write(path, &report.census)?;
            }
            if let Some(path) = roots {
                std::fs::write(path, &report.roots)?;
            }
            for line in &report.lines {
                println!("{line}");
            }
            if strict && report.failures != 0 {
                bail!(
                    "the byte-cell births check has {} failure(s): a native can bear a byte cell \
                     the facts do not know of, or a rule no longer holds",
                    report.failures
                );
            }
            for pair in must_fail_with_slot_reader {
                let Some((function, slot)) = pair.split_once('=') else {
                    bail!("--must-fail-with-slot-reader wants <function>=<slot>");
                };
                let Some(reader) = (0..g.nodes.len()).find(|&i| g.spellings(i).contains(&function))
                else {
                    bail!("--must-fail-with-slot-reader {function}: no such function");
                };
                let Some(users) = g.users_of_data.get_mut(slot) else {
                    bail!("--must-fail-with-slot-reader {slot}: no function names such data");
                };
                users.push(reader);
                let report = perry_gc_effects::births::check(
                    &g,
                    &res.indirect_pred,
                    &birth_rules,
                    &natives,
                    &births,
                    &undeclared,
                )?;
                g.users_of_data.get_mut(slot).unwrap().pop();
                let found = report
                    .lines
                    .iter()
                    .find(|l| l.contains("NEW CALLER of a cut") && l.contains(function));
                let Some(found) = found else {
                    bail!("the check cannot fail: {function} reads {slot} unnoticed");
                };
                println!("births-proof: one more reader of {slot}: {found}");
            }
            let again = |rules: &[perry_gc_effects::Rule], undeclared: &[String]| {
                perry_gc_effects::births::check(
                    &g,
                    &res.indirect_pred,
                    rules,
                    &natives,
                    &births,
                    undeclared,
                )
            };
            for name in must_fail_undeclared {
                let failed = again(&birth_rules, std::slice::from_ref(&name))?.failed_natives;
                if failed != [name.clone()] {
                    bail!("the check cannot fail: {name} undeclared, failing natives {failed:?}");
                }
                println!("births-proof: {name} undeclared: the check fails for it");
            }
            for pattern in must_fail_without_cut {
                let Some(at) = birth_rules
                    .iter()
                    .position(|r| r.kind == "in-hand" && r.pattern == pattern)
                else {
                    bail!("--must-fail-without-cut {pattern}: no such in-hand rule");
                };
                let cut = birth_rules.remove(at);
                let failed = again(&birth_rules, &undeclared)?.failed_natives.len();
                birth_rules.insert(at, cut);
                if failed == 0 {
                    bail!("the check cannot fail: no native fails without the cut {pattern}");
                }
                println!("births-proof: without the cut {pattern}: {failed} natives fail");
            }
            for function in must_fail_with_birth {
                let text =
                    format!("{birth_text}\nbirth exact {function} -- a birth nobody declared\n");
                let report = again(&load_rules(&text)?, &undeclared)?;
                // Red is enough: nothing need attribute a job to a native. The
                // failure must be the one of a path to this birth, not of a
                // rule that matches nothing.
                let found = report
                    .lines
                    .iter()
                    .filter(|l| l.contains("reach a byte-cell birth") && l.contains(&function))
                    .count();
                if found == 0 {
                    bail!("the check cannot fail: a birth in {function} goes unnoticed");
                }
                println!("births-proof: a birth in {function}: {found} failures");
            }
        }
        Command::Why { archives, symbols } => {
            let (g, res) = analyze(&archives, &rules, &root)?;
            for name in symbols {
                println!(
                    "== {name}: {}",
                    res.table
                        .get(&name)
                        .map(|e| e.class.to_string())
                        .unwrap_or_else(|| "not exported".into())
                );
                for mode in Mode::ALL {
                    println!("  [{}]", mode.name());
                    for step in res.witness_path(&g, &name, mode) {
                        println!("    {step}");
                    }
                }
            }
        }
    }
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("perry-gc-effects: {e:#}");
        std::process::exit(1);
    }
}
