//! Phase 2 of exp/llvm-inprocess: **native module construction** — function
//! bodies are built in memory through the LLVM C API instead of being
//! concatenated into module-scale IR text and re-parsed.
//!
//! Mode selection reuses the `PERRY_LLVM_INPROCESS` env var (already part of
//! both cache keys):
//!
//! * `1`/`on`/`true` — transport mode: whole-module text parsed in-process
//!   (`inprocess.rs`).
//! * `native` — this module: only the module *skeleton* (globals, declares,
//!   attribute groups, metadata — a few KB) is textual; every function body
//!   is constructed natively from the finalized per-function line stream.
//! * `diff` — the migration harness: builds the module BOTH ways in the same
//!   LLVM, prints both, diffs the normalized prints per function, and returns
//!   the text-parsed arm's object. Any non-cosmetic difference is a
//!   construction bug — report it, never normalize it away silently.
//!
//! Codegen-unit splitting is ported (`compile_module_units_native`): each
//! unit is its own context+module, functions stream with external linkage
//! forced, and unit objects partial-link exactly like the text path. The
//! only remaining text fallthrough is `emit_ir_only` (bitcode-link mode),
//! which by definition WANTS the whole-module text.
//!
//! Construction consumes `LlFunction::for_each_final_line` — the finalized
//! per-line stream including entry-alloca hoists, boundary splices and
//! return-site rewrites, shared with `to_ir` so those transforms have
//! exactly one implementation. No per-function text is materialized on this
//! path. (Until #7302 `has_try` functions were an exception, because the
//! setjmp volatile pass needed whole-function analysis and forced a text
//! render; invoke/landingpad deleted that pass, so no such exception
//! remains.) What
//! stops existing everywhere is the module-scale concatenation and the
//! full-grammar LLVM parse. The follow-up (typed `LlInst` variants) removes
//! the remaining per-LINE formatting; the `instructions=` counter logged per
//! module is that migration's ratchet.

use anyhow::{Context as _, Result, anyhow};
use inkwell::context::Context;
use inkwell::module::Module;

use crate::module::LlModule;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeMode {
    Off,
    Native,
    Diff,
}

pub fn native_mode() -> NativeMode {
    if crate::fallback_diag::enabled() {
        return NativeMode::Off;
    }
    match std::env::var("PERRY_LLVM_INPROCESS").as_deref() {
        Ok("native") => NativeMode::Native,
        Ok("diff") => NativeMode::Diff,
        _ => NativeMode::Off,
    }
}

/// Large split modules default to native construction: this is where serially
/// rendering module-scale IR is catastrophic and where independent LLVM
/// contexts provide useful parallelism. Small/single-unit modules retain the
/// mature text transport unless `=native` is explicit.
pub fn native_units_mode() -> NativeMode {
    if crate::fallback_diag::enabled() {
        return NativeMode::Off;
    }
    match std::env::var("PERRY_LLVM_INPROCESS").as_deref() {
        Ok("0" | "off" | "false" | "1" | "on" | "true") => NativeMode::Off,
        Ok("diff") => NativeMode::Diff,
        Ok("native") => NativeMode::Native,
        // #9856: `--debug-symbols` line markers are turned into DWARF by a
        // pass over module TEXT (`crate::debug_info`), which native
        // construction never materializes — keep debug builds on the text
        // transport.
        Err(_) if std::env::var_os("PERRY_DEBUG_SYMBOLS").is_some() => NativeMode::Off,
        Err(_) => NativeMode::Native,
        Ok(_) => NativeMode::Off,
    }
}

/// Build the module natively: parse the skeleton text, then construct every
/// function body through the C API via the dialect reader.
fn build_native_module<'ctx>(context: &'ctx Context, llmod: &LlModule) -> Result<Module<'ctx>> {
    let skeleton = llmod.skeleton_ir();
    let funcs = llmod.deduped_function_refs();
    let module = crate::inprocess::parse_ir_text(context, &skeleton, "perry_native_module")?;
    // The numbered metadata the skeleton defines, built on the same lines.
    let metadata = crate::dialect::NumberedMetadata::from_ir(&skeleton);
    let gc_leaf_callees =
        crate::gc_call_effects::transitive_leaf_functions(&llmod.gc_effects(), &funcs);
    let (typed_insts, raw_insts) =
        stream_functions(context, &module, &metadata, &funcs, false, &gc_leaf_callees)?;
    log::debug!(
        "perry-codegen: native construction built {} functions, {} typed + {} raw instructions \
         (ratchet: raw -> 0), skeleton {} bytes",
        funcs.len(),
        typed_insts,
        raw_insts,
        skeleton.len()
    );
    Ok(module)
}

/// Stream every function's finalized items into the module. Returns
/// `(typed, raw)` instruction totals — the migration ratchet.
fn stream_functions<'ctx>(
    context: &'ctx Context,
    module: &Module<'ctx>,
    metadata: &crate::dialect::NumberedMetadata<'ctx>,
    funcs: &[&crate::function::LlFunction],
    force_external: bool,
    gc_leaf_callees: &std::collections::HashSet<String>,
) -> Result<(usize, usize)> {
    let mut typed_insts = 0usize;
    let mut raw_insts = 0usize;
    for f in funcs {
        let header = synth_define_header(f, force_external);
        let mut stream = crate::dialect::FnStream::begin(context, module, metadata, &header)
            .map_err(|e| anyhow!("native IR construction failed in @{}: {:#}", f.name, e))?;
        if f.personality.is_some() || f.stack_map_requested() {
            // Invoke-EH phi predecessors and precise-root lowering both need
            // whole-function analysis. The latter turns shadow-slot binds
            // into addrspace(1) roots before RS4GC; streaming the pre-lowered
            // FinalItems would produce a verifier-clean module with no roots.
            // This remains native construction: only one finalized function
            // is materialized and fed through the closed dialect line reader,
            // never parsed as module-scale IR.
            let fn_text = f.to_ir_with_gc_leaf_callees(gc_leaf_callees);
            for line in fn_text.lines().skip(1) {
                stream.line(line).map_err(|e| {
                    anyhow!(
                        "native IR construction failed in @{}:\n{}\n--- function IR ---\n{}",
                        f.name,
                        e,
                        fn_text
                    )
                })?;
            }
        } else {
            // The common case: finalized items stream straight into the
            // C-API builder — typed instructions carry no text at all.
            f.for_each_final_item::<anyhow::Error>(&mut |item| stream.item(&item))
                .map_err(|e| anyhow!("native IR construction failed in @{}: {:#}", f.name, e))?;
        }
        let (t, r) = stream
            .finish()
            .map_err(|e| anyhow!("native IR construction failed in @{}: {:#}", f.name, e))?;
        typed_insts += t;
        raw_insts += r;
    }
    Ok((typed_insts, raw_insts))
}

enum FrozenItem {
    Label(String),
    Blank,
    Text(String),
    Inst(crate::inst::LlInst),
}
enum FrozenLines {
    /// The function's whole final text. One string: an entry and an
    /// allocation per line are four times the size of the lines, and every
    /// unit that waits for a worker holds its functions.
    Text(String),
    Items(Vec<FrozenItem>),
}

impl FrozenLines {
    /// How many items [`Self::for_each`] visits.
    fn len(&self) -> usize {
        match self {
            Self::Text(text) => body_lines(text).count(),
            Self::Items(items) => items.len(),
        }
    }

    /// Every item of the body, without the `define` line and the closing
    /// brace.
    fn for_each<E>(
        &self,
        mut visit: impl FnMut(crate::function::FinalItem<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        use crate::function::FinalItem as FI;
        match self {
            Self::Text(text) => body_lines(text).try_for_each(|line| visit(FI::Text(line))),
            Self::Items(items) => items.iter().try_for_each(|item| {
                visit(match item {
                    FrozenItem::Label(s) => FI::Label(s),
                    FrozenItem::Blank => FI::Blank,
                    FrozenItem::Text(s) => FI::Text(s),
                    FrozenItem::Inst(i) => FI::Inst(i),
                })
            }),
        }
    }
}

/// The lines between a function text's `define` line and its closing brace.
fn body_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().skip(1).filter(|line| *line != "}")
}

struct FrozenFunction {
    name: String,
    header: String,
    body: FrozenLines,
}
struct FrozenUnit {
    skeleton: String,
    functions: Vec<FrozenFunction>,
    function_count: usize,
}

impl FrozenUnit {
    /// Feed the exact input of the unit into its store key: every item as the
    /// line the text transport would write. One line buffer is reused rather
    /// than materializing a second whole-unit text representation.
    fn feed(&self, mut field: impl FnMut(&[u8])) {
        field(b"native");
        field(self.skeleton.as_bytes());
        let mut line = String::new();
        for function in &self.functions {
            field(function.name.as_bytes());
            field(function.header.as_bytes());
            field(&(function.body.len() as u64).to_le_bytes());
            let fed = function.body.for_each::<std::convert::Infallible>(|item| {
                use crate::function::FinalItem as FI;
                let (kind, text) = match item {
                    FI::Label(text) => ("l", text),
                    FI::Text(text) => ("t", text),
                    FI::Blank => ("b", ""),
                    FI::Inst(inst) => {
                        line.clear();
                        inst.render_into(&mut line);
                        ("i", line.as_str())
                    }
                };
                field(kind.as_bytes());
                field(text.as_bytes());
                Ok(())
            });
            let Ok(()) = fed;
        }
    }
}

/// One function of a unit, frozen the moment the unit layout rendered it
/// (`LlModule::into_codegen_unit_parts_with`).
struct FrozenEntry {
    name: String,
    estimated_ir_bytes: usize,
    body: Result<FrozenBody>,
}

enum FrozenBody {
    /// Windows SEH funclets (`catchswitch`/`catchpad`/`catchret`) have no
    /// inkwell builders. LLVM's in-process assembly parser builds only these
    /// exceptional functions, from this forced-external text in the skeleton;
    /// all ordinary bodies remain on the typed C-API path.
    Skeleton(String),
    /// A body the worker constructs, with the declaration the skeleton
    /// carries for it.
    Constructed {
        declaration: String,
        function: FrozenFunction,
    },
}

/// Freeze one function into its worker payload. `text` is the function's
/// final rendering (`to_ir_with_gc_leaf_callees`), which the unit layout
/// produced for its reference scan; the function is dropped on return.
fn freeze_function(
    f: crate::function::LlFunction,
    text: &str,
    estimated_ir_bytes: usize,
) -> FrozenEntry {
    let body = (|| -> Result<FrozenBody> {
        if f.personality.is_some() {
            return Ok(FrozenBody::Skeleton(crate::module::force_external_linkage(
                &f,
                text.to_string(),
            )));
        }
        let body = if f.stack_map_requested() {
            // `to_ir` is where precise roots are lowered, so the payload is
            // its text; the function's graph is not retained.
            FrozenLines::Text(text.to_string())
        } else {
            let mut items = Vec::new();
            f.for_each_final_item::<anyhow::Error>(&mut |item| {
                use crate::function::FinalItem as FI;
                items.push(match item {
                    FI::Label(s) => FrozenItem::Label(s.to_string()),
                    FI::Blank => FrozenItem::Blank,
                    FI::Text(s) => FrozenItem::Text(s.to_string()),
                    FI::Inst(i) => FrozenItem::Inst(i.clone()),
                });
                Ok(())
            })?;
            FrozenLines::Items(items)
        };
        Ok(FrozenBody::Constructed {
            declaration: crate::module::declare_line_for(&f),
            function: FrozenFunction {
                name: f.name.clone(),
                header: synth_define_header(&f, true),
                body,
            },
        })
    })();
    FrozenEntry {
        name: f.name.clone(),
        estimated_ir_bytes,
        body,
    }
}

/// Assemble one unit's worker payload from its frozen functions: the
/// skeleton text LLVM parses (`pre`, `post`, the module's external table and
/// one declaration per constructed body) and the bodies themselves.
fn freeze_unit(
    part: crate::module::OwnedCodegenUnitPart<FrozenEntry>,
    external_declarations: &[(String, String)],
) -> Result<FrozenUnit> {
    let crate::module::OwnedCodegenUnitPart {
        pre,
        post,
        funcs,
        copies,
        ..
    } = part;
    let mut skeleton = format!("{pre}{post}");
    // Text units minimize declarations with a rendered-reference scan. Typed
    // instructions can name helpers without passing through that textual scan
    // (e.g. shadow-slot maintenance), so native construction uses the complete
    // external table. This is small compared with the bodies we deliberately
    // no longer render. Avoid duplicating declarations already selected into
    // `part.pre`.
    let mut declared: std::collections::HashSet<String> = skeleton
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            if let Some(name) = crate::module::global_symbol_name(line) {
                return Some(name.trim_start_matches('@').to_string());
            }
            if line.starts_with("declare ") || line.starts_with("define ") {
                let (_, tail) = line.split_once('@')?;
                return tail.split_once('(').map(|(name, _)| name.to_string());
            }
            None
        })
        .collect();
    for (name, line) in external_declarations {
        if declared.insert(name.clone()) {
            skeleton.push_str(line);
            skeleton.push('\n');
        }
    }
    let function_count = funcs.len();
    let mut functions = Vec::with_capacity(function_count + copies.len());
    for entry in funcs {
        match entry.body? {
            FrozenBody::Skeleton(text) => {
                skeleton.push_str(&text);
                skeleton.push('\n');
            }
            FrozenBody::Constructed {
                declaration,
                function,
            } => {
                skeleton.push_str(&declaration);
                skeleton.push('\n');
                functions.push(function);
            }
        }
    }
    // `available_externally` bodies of other units' callees: the identical
    // final text, streamed as text items like a stack-map function's body.
    for copy in copies {
        let header = copy.text.lines().next().unwrap_or_default().to_string();
        skeleton.push_str(&copy.declaration);
        skeleton.push('\n');
        functions.push(FrozenFunction {
            name: copy.name,
            header,
            body: FrozenLines::Text(copy.text),
        });
    }
    Ok(FrozenUnit {
        skeleton,
        functions,
        function_count,
    })
}

fn stream_frozen_functions<'ctx>(
    context: &'ctx Context,
    module: &Module<'ctx>,
    metadata: &crate::dialect::NumberedMetadata<'ctx>,
    funcs: Vec<FrozenFunction>,
) -> Result<(usize, usize)> {
    let (mut typed, mut raw) = (0usize, 0usize);
    for f in funcs {
        let mut stream = crate::dialect::FnStream::begin(context, module, metadata, &f.header)
            .map_err(|e| anyhow!("native IR construction failed in @{}: {e:#}", f.name))?;
        f.body
            .for_each(|item| stream.item(&item))
            .map_err(|e| dump_dialect_failure(&f, e))?;
        let (t, r) = stream.finish().map_err(|e| dump_dialect_failure(&f, e))?;
        typed += t;
        raw += r;
    }
    Ok((typed, raw))
}

/// Diagnostic for a dialect construction failure (e.g. "register %rN was used
/// but never defined"): name the offending function and, when
/// `PERRY_DIALECT_DUMP=<dir>` is set, write the function's full constructed IR
/// text (typed insts rendered via `render_into`) to `<dir>/<name>.ll` so the
/// malformed use site is visible. The failing unit never parses, so the normal
/// `PERRY_SAVE_LL` post-parse dump cannot capture it.
fn dump_dialect_failure(f: &FrozenFunction, e: anyhow::Error) -> anyhow::Error {
    if let Ok(dir) = std::env::var("PERRY_DIALECT_DUMP") {
        let _ = std::fs::create_dir_all(&dir);
        let mut buf = String::new();
        buf.push_str(&f.header);
        buf.push('\n');
        let _ = f.body.for_each::<std::convert::Infallible>(|item| {
            use crate::function::FinalItem as FI;
            match item {
                FI::Label(s) | FI::Text(s) => buf.push_str(s),
                FI::Blank => {}
                FI::Inst(i) => i.render_into(&mut buf),
            }
            buf.push('\n');
            Ok(())
        });
        let safe: String = f
            .name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let _ = std::fs::write(format!("{dir}/{safe}.ll"), &buf);
    }
    anyhow!("native IR construction failed in @{}: {e:#}", f.name)
}

/// Native construction for a module large enough to split into codegen
/// units (#5391): each unit is its own context+module (peak RSS stays
/// ~whole/n, same bound as the per-unit clang model), functions stream with
/// external linkage forced (mirror of `render_fn_external`), and the unit
/// objects partial-link exactly like the text path.
pub fn compile_module_units_native(
    llmod: &mut LlModule,
    n: usize,
    target: Option<&str>,
    module_prefix: &str,
) -> Result<Vec<u8>> {
    let workers = crate::workers::unit_workers();
    compile_module_units_native_with_workers(llmod, n, target, module_prefix, workers)
}

/// [`compile_module_units_native`] with an explicit worker count. Results are
/// slotted by unit index and merged in that order, so the merged object is the
/// same for every `workers`.
fn compile_module_units_native_with_workers(
    llmod: &mut LlModule,
    n: usize,
    target: Option<&str>,
    module_prefix: &str,
    workers: usize,
) -> Result<Vec<u8>> {
    if llmod.deduped_function_refs().len() <= 1 || n <= 1 {
        return compile_module_native(llmod, target, module_prefix);
    }
    // #10399: this stream is pushed into every unit. A declaration omitting
    // `thread_local` for a global this module defines thread-local lands in
    // a unit with a different symbol identity, and `ld -r` rejects the object:
    //   "TLS definition ... mismatches non-TLS reference".
    // Make the table agree with the definitions before it is handed out.
    let tls_globals = llmod.thread_local_global_names();
    let tls = llmod.thread_local_specifier();
    let mut external_declarations: std::collections::BTreeMap<String, String> = llmod
        .declaration_lines()
        .filter(|(name, _)| !llmod.has_function(name))
        .map(|(name, line)| {
            let line = if tls_globals.contains(name)
                && !line.contains(" thread_local ")
                && !line.contains(" thread_local(")
            {
                line.replacen(" = external ", &format!(" = external {tls} "), 1)
            } else {
                line.to_string()
            };
            (name.to_string(), line)
        })
        .collect();
    // Import metadata can precede the generated definition. Derive data
    // declarations from that definition, including hidden binding and TLS,
    // just as layout_codegen_units does for the text stream.
    for definition in llmod.global_definition_lines() {
        let Some(name) = crate::module::global_symbol_name(definition) else {
            continue;
        };
        if let Some(slot) = external_declarations.get_mut(name.trim_start_matches('@')) {
            if let Some(declaration) = crate::module::external_decl_for_global(definition) {
                *slot = declaration;
            }
        }
    }
    let external_declarations: Vec<_> = external_declarations.into_iter().collect();
    let budget = crate::workers::current_budget();
    let finishers = budget.as_ref().map_or(workers, |budget| {
        crate::workers::text_finish_threads(
            workers,
            budget.memory(),
            llmod.estimated_function_ir_bytes() as u64,
        )
    });
    let target_triple = llmod.target_triple.clone();
    let owned_module = std::mem::replace(llmod, LlModule::new(target_triple));
    // Every function is frozen as the unit layout renders it, and its
    // lowering-owned graph is released right there; what the units retain
    // until their worker takes them is the immutable payload alone.
    let mut parts: Vec<Option<crate::module::OwnedCodegenUnitPart<FrozenEntry>>> = owned_module
        .into_codegen_unit_parts_with(n, finishers, freeze_function)
        .into_iter()
        .map(Some)
        .collect();
    let unit_timings = std::env::var("PERRY_CODEGEN_UNIT_TIMINGS").is_ok();
    let show_progress = matches!(
        std::env::var("PERRY_CODEGEN_PROGRESS").as_deref(),
        Ok("1" | "all")
    ) || unit_timings;
    let phase_lines = crate::codegen::phase_lines();
    let unit_total = parts.len();
    // Root lowering was selected while the module was produced. Preserve that
    // exact backend choice across the worker boundary instead of re-reading
    // fresh thread-local defaults in each LLVM thread (#8070).
    let native_roots = crate::codegen::helpers::native_stack_roots_enabled();
    if show_progress {
        eprintln!(
            "[perry] codegen: {module_prefix}: {unit_total} codegen units frozen for worker threads"
        );
    }
    // Freeze the lowering-owned Rc/RefCell graph before sharing work. Worker
    // threads receive only owned immutable strings and typed instructions.
    // A few locally-defined wrappers are also predeclared during lowering.
    // The complete external table must exclude those names, matching
    // `LlModule::skeleton_ir`; cross-unit declarations with their actual
    // signatures already live in each part's filtered `pre`.
    let llvm_started = std::time::Instant::now();
    let unit_store = crate::unit_cache::current();
    #[cfg(test)]
    let test_budget = crate::inprocess::test_rs4gc_budget_cap();
    let compile_one = |i: usize, unit: FrozenUnit| -> Result<Vec<u8>> {
        let started = std::time::Instant::now();
        let (effective_target, args) = crate::linker::native_plan_args(target, native_roots);
        let stored = unit_store.as_ref().map(|store| {
            let mut key = store.key(
                &effective_target,
                args.iter().map(String::as_str),
                native_roots,
            );
            unit.feed(|bytes| key.field(bytes));
            store.entry(key)
        });
        if let Some(bytes) = stored.as_ref().and_then(|entry| entry.reuse()) {
            if show_progress {
                eprintln!(
                    "[perry] codegen: {module_prefix}: reused object for LLVM unit {}/{}",
                    i + 1,
                    unit_total
                );
            }
            return Ok(bytes);
        }
        let FrozenUnit {
            skeleton,
            functions,
            function_count,
        } = unit;
        let context = Context::create();
        let module = crate::inprocess::parse_ir_text(&context, &skeleton, "perry_native_module")
            .with_context(|| format!("unit {i} skeleton"))?;
        // The unit's numbered metadata (the referenced subset the skeleton
        // defines), built on the same lines.
        let metadata = crate::dialect::NumberedMetadata::from_ir(&skeleton);
        // The parser owns its LLVM values. No input text is needed by LLVM.
        drop(skeleton);
        let (t, r) = stream_frozen_functions(&context, &module, &metadata, functions)
            .with_context(|| format!("unit {i}"))?;
        debug_dump(&module, &format!("{module_prefix}.unit{i}"));
        let mut stats = crate::inprocess::UnitCodegenStats::default();
        let stats_out = unit_timings.then_some(&mut stats);
        let optimize = || {
            crate::inprocess::optimize_and_emit_module_with_stats(
                &module,
                &effective_target,
                &args,
                native_roots,
                stats_out,
            )
        };
        #[cfg(test)]
        let optimized = crate::inprocess::with_inherited_test_rs4gc_budget(test_budget, optimize);
        #[cfg(not(test))]
        let optimized = optimize();
        let unit_bytes = optimized.with_context(|| format!("unit {i}"))?;
        // Assembly finishing and partial linking need only the emitted bytes.
        drop(module);
        drop(context);
        if unit_timings {
            let widest = |w: &Option<(String, usize)>| {
                w.as_ref()
                    .map(|(name, n)| format!("{name} {n}"))
                    .unwrap_or_else(|| "-".to_string())
            };
            let growth = if stats.pre_rewrite_instructions > 0 {
                stats.post_rewrite_instructions as f64 / stats.pre_rewrite_instructions as f64
            } else {
                0.0
            };
            eprintln!(
                "[perry] codegen: {module_prefix}: unit {}/{unit_total}: {} fns; pre-RS4GC {} instrs (widest {}); post-RS4GC {} instrs (x{growth:.1}; widest {}); rs4gc {:.1}s, opt {:.1}s, emit {:.1}s",
                i + 1,
                stats.functions,
                stats.pre_rewrite_instructions,
                widest(&stats.pre_rewrite_widest),
                stats.post_rewrite_instructions,
                widest(&stats.post_rewrite_widest),
                stats.rewrite_secs,
                stats.optimize_secs,
                stats.emit_secs,
            );
        }
        let obj = crate::linker::finish_native_pieces(unit_bytes, &effective_target, &args)
            .with_context(|| format!("unit {i}"))?;
        if let Some(entry) = &stored {
            entry.publish(&format!("{}/{unit_total}", i + 1), &obj)?;
        }
        log::debug!(
            "perry-codegen: native unit {i}: {} fns, {t} typed + {r} raw insts, {:.3}s",
            function_count,
            started.elapsed().as_secs_f64()
        );
        Ok(obj)
    };

    // Under a compile budget (`crate::workers`), the first worker runs on the
    // module job's own CPU slot; every other worker holds a slot and the
    // largest unit's memory estimate while it compiles a unit, and stops
    // waiting for one once every unit is claimed.
    let part_bytes: Vec<u64> = parts
        .iter()
        .flatten()
        .map(|part| {
            let functions: usize = part.funcs.iter().map(|f| f.estimated_ir_bytes).sum();
            (part.pre.len() + part.post.len() + functions) as u64
        })
        .collect();
    let unit_memory =
        crate::workers::unit_memory_estimate(part_bytes.iter().copied().max().unwrap_or(0));
    let jobs = crate::workers::units_at_once(
        workers,
        parts.len(),
        budget.as_ref().map_or(u64::MAX, |budget| budget.memory()),
        unit_memory,
    );
    // Between the units of a short compile the C library's heap gives back
    // what LLVM freed; with memory to spare that is wasted time.
    let memory_bound = jobs < workers.min(parts.len());
    // The lowering's graph is gone: from here the module holds the units that
    // are left and the one its own thread's slot compiles.
    let mut waiting_bytes: u64 = part_bytes.iter().sum();
    let mut charge = crate::workers::current_module_charge();
    if let Some(charge) = &mut charge {
        charge.set(waiting_bytes + unit_memory);
    }
    let estimated_mib = waiting_bytes as f64 / 1_048_576.0;
    if show_progress {
        eprintln!(
            "[perry] codegen: {module_prefix}: freeze/LLVM pipeline started: {unit_total} units, {jobs} workers, ~{estimated_mib:.1} MiB estimated IR"
        );
    }
    let unclaimed_units = std::sync::atomic::AtomicUsize::new(parts.len());
    let memory_trace = crate::workers::memory_trace_enabled();
    let frozen = std::sync::atomic::AtomicUsize::new(0);
    let mut slots: Vec<Option<Result<Vec<u8>>>> = (0..parts.len()).map(|_| None).collect();
    // The producer assembles each unit's skeleton as a worker frees up, so
    // only a bounded window of assembled skeletons exists at once. Workers
    // return their result through a second channel.
    let (sender, receiver) =
        std::sync::mpsc::sync_channel::<(usize, Result<FrozenUnit>)>(jobs.max(1));
    let (result_sender, result_receiver) =
        std::sync::mpsc::channel::<(usize, std::time::Duration, Result<Vec<u8>>)>();
    let receiver = std::sync::Mutex::new(receiver);
    std::thread::scope(|scope| {
        for worker_index in 0..jobs {
            let result_sender = result_sender.clone();
            let receiver = &receiver;
            let compile_one = &compile_one;
            let budget = budget.as_deref();
            let unclaimed_units = &unclaimed_units;
            // LLVM recursion depth scales with function size, and a post-RS4GC
            // relocation-fan-out function reaches millions of instructions
            // (#8082) — Rust's default 2 MiB worker stack SIGBUSes on the
            // guard page mid-pass with no crash report. Reserve a deep stack;
            // it is address space, not resident memory, until touched.
            std::thread::Builder::new()
                .name(format!("perry-llvm-unit-{worker_index}"))
                .stack_size(64 * 1024 * 1024)
                .spawn_scoped(scope, move || loop {
                    let units_left =
                        || unclaimed_units.load(std::sync::atomic::Ordering::SeqCst) > 0;
                    let _grant = match budget {
                        Some(budget) if worker_index > 0 => {
                            match budget.acquire_while(unit_memory, units_left) {
                                Some(grant) => Some(grant),
                                None => break,
                            }
                        }
                        _ => None,
                    };
                    let received = {
                        let queue = receiver.lock().expect("native freeze queue poisoned");
                        if !units_left() {
                            break;
                        }
                        unclaimed_units.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                        queue.recv()
                    };
                    let Ok((i, frozen_unit)) = received else {
                        break;
                    };
                    let unit_started = std::time::Instant::now();
                    let resident_before = if memory_trace {
                        crate::workers::reset_peak_resident();
                        crate::workers::resident_bytes()
                    } else {
                        None
                    };
                    let out = frozen_unit.and_then(|unit| compile_one(i, unit));
                    if let Some(((rss, _), (_, hwm))) =
                        resident_before.zip(crate::workers::resident_bytes())
                    {
                        eprintln!(
                            "[perry] memtrace: {module_prefix}: unit {}/{unit_total}: resident {:.0} MiB before, peak +{:.0} MiB",
                            i + 1,
                            rss as f64 / 1_048_576.0,
                            hwm.saturating_sub(rss) as f64 / 1_048_576.0
                        );
                    }
                    if result_sender
                        .send((i, unit_started.elapsed(), out))
                        .is_err()
                    {
                        break;
                    }
                })
                .expect("spawn LLVM unit worker");
        }
        drop(result_sender);
        let freeze_started = std::time::Instant::now();
        let report_step = (unit_total / 20).max(1);
        let enqueue = |i: usize, part: crate::module::OwnedCodegenUnitPart<FrozenEntry>| -> bool {
            if unit_timings {
                // Name the widest body before LLVM ever sees it: the one
                // irreducible function in a bundle is the one that sets the
                // unit's time and memory, and a stuck unit number alone does
                // not say which (#8583).
                if let Some(widest) = part.funcs.iter().max_by_key(|f| f.estimated_ir_bytes) {
                    eprintln!(
                        "[perry] codegen: {module_prefix}: unit {}/{unit_total}: {} fns, ~{:.1} MiB estimated IR, widest {} (~{:.1} MiB)",
                        i + 1,
                        part.funcs.len(),
                        part.funcs
                            .iter()
                            .map(|f| f.estimated_ir_bytes)
                            .sum::<usize>() as f64
                            / 1_048_576.0,
                        widest.name,
                        widest.estimated_ir_bytes as f64 / 1_048_576.0
                    );
                }
            }
            let unit = freeze_unit(part, &external_declarations);
            if sender.send((i, unit)).is_err() {
                return false;
            }

            let done = frozen.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            if show_progress && (done == unit_total || done % report_step == 0) {
                let elapsed = freeze_started.elapsed().as_secs_f64();
                let eta = elapsed * unit_total.saturating_sub(done) as f64 / done as f64;
                eprintln!(
                    "[perry] codegen: {module_prefix}: froze {done}/{unit_total} units ({:.0}%; {:.1}s elapsed; ETA ~{:.1}s)",
                    done as f64 * 100.0 / unit_total as f64,
                    elapsed,
                    eta
                );
            }
            true
        };

        // One assembled unit per worker; assembling the next one after a
        // unit completes is a small producer step.
        let max_in_flight = jobs.clamp(1, unit_total);
        let mut next = 0usize;
        let mut in_flight = 0usize;
        while next < max_in_flight {
            let part = parts[next]
                .take()
                .expect("an undispatched native unit still holds its frozen functions");
            if !enqueue(next, part) {
                break;
            }
            next += 1;
            in_flight += 1;
        }

        let mut done = 0usize;
        let mut slowest = (std::time::Duration::ZERO, 0);
        while done < unit_total && in_flight != 0 {
            let Ok((i, attempt_elapsed, out)) = result_receiver.recv() else {
                break;
            };
            // The error itself, at once: the caller returns it only when every
            // other unit has run.
            let (outcome, error) = match &out {
                Ok(_) => ("finished", String::new()),
                Err(error) => ("FAILED", format!(": {error:#}")),
            };
            slots[i] = Some(out);
            done += 1;
            in_flight -= 1;
            waiting_bytes -= part_bytes[i];
            if memory_bound {
                crate::workers::return_freed_c_heap();
            }
            if let Some(charge) = &mut charge {
                charge.set(waiting_bytes + unit_memory);
            }
            crate::codegen::report_job(crate::codegen::JobProgress::Units {
                done,
                total: unit_total,
            });
            crate::codegen::note(|| format!("LLVM units {done}/{unit_total}"));
            slowest = slowest.max((attempt_elapsed, i + 1));
            if show_progress || (phase_lines && !error.is_empty()) {
                let elapsed = llvm_started.elapsed().as_secs_f64();
                let eta = if done < unit_total {
                    elapsed / done as f64 * (unit_total - done) as f64
                } else {
                    0.0
                };
                eprintln!(
                    "[perry] codegen: {module_prefix}: LLVM unit {}/{} {outcome} ({:.1}s; {} complete; elapsed {:.1} min; ETA ~{:.1} min){error}",
                    i + 1,
                    unit_total,
                    attempt_elapsed.as_secs_f64(),
                    done,
                    elapsed / 60.0,
                    eta / 60.0
                );
            }

            if next < unit_total {
                let part = parts[next]
                    .take()
                    .expect("an undispatched native unit still holds its frozen functions");
                if enqueue(next, part) {
                    next += 1;
                    in_flight += 1;
                }
            }
        }
        drop(sender);
        if phase_lines {
            eprintln!(
                "[perry] codegen: {module_prefix}: {done} LLVM units in {:.1}s ({jobs} workers, ~{estimated_mib:.1} MiB estimated IR, slowest unit {}: {:.1}s)",
                llvm_started.elapsed().as_secs_f64(),
                slowest.1,
                slowest.0.as_secs_f64()
            );
        }
    });
    let mut objs = Vec::with_capacity(unit_total);
    for (i, slot) in slots.into_iter().enumerate() {
        objs.push(
            slot.expect("every native codegen unit is compiled")
                .with_context(|| format!("native codegen unit {}/{} failed", i + 1, unit_total))?,
        );
    }
    let merge_started = std::time::Instant::now();
    if show_progress {
        let object_mib = objs.iter().map(Vec::len).sum::<usize>() as f64 / 1_048_576.0;
        eprintln!(
            "[perry] codegen: {module_prefix}: merging {unit_total} unit objects (~{object_mib:.1} MiB) into one linker input"
        );
    }
    let merged = crate::linker::merge_unit_objects(&objs);
    if show_progress || phase_lines {
        match &merged {
            Ok(bytes) => eprintln!(
                "[perry] codegen: {module_prefix}: merged {unit_total} unit objects into {:.1} MiB in {:.1}s",
                bytes.len() as f64 / 1_048_576.0,
                merge_started.elapsed().as_secs_f64()
            ),
            Err(_) => eprintln!(
                "[perry] codegen: {module_prefix}: merging {unit_total} unit objects failed after {:.1}s",
                merge_started.elapsed().as_secs_f64()
            ),
        }
    }
    merged
}

/// Unit-split differential harness: text-rendered units through the
/// in-process transport vs natively-constructed units, merged objects
/// byte-compared. Returns the text arm (the trusted reference).
pub fn compile_module_units_diff(
    llmod: &mut LlModule,
    n: usize,
    target: Option<&str>,
    module_prefix: &str,
) -> Result<Vec<u8>> {
    let units = llmod.render_codegen_units(n);
    let text_unit_count = units.len();
    // The point is to run both arms.
    let _no_reuse = crate::unit_cache::enter(None);
    let bytes_text = crate::linker::compile_units_to_object(&units, target)?;
    match compile_module_units_native(llmod, n, target, module_prefix) {
        Err(e) => {
            eprintln!("perry: [ir-diff] native unit construction FAILED (text arm used): {e:#}");
        }
        Ok(bytes_native) => {
            if bytes_text == bytes_native {
                eprintln!(
                    "perry: [ir-diff] OK — native and text unit arms emit byte-identical merged \
                    objects ({} bytes, {} units)",
                    bytes_text.len(),
                    text_unit_count
                );
            } else {
                eprintln!(
                    "perry: [ir-diff] MISMATCH — merged unit objects differ (text {} vs native {})",
                    bytes_text.len(),
                    bytes_native.len()
                );
            }
        }
    }
    Ok(bytes_text)
}

/// The plan argv for a natively-built module. Uses the same decision code as
/// the text path (`build_clang_compile_plan`).
fn plan_for(target: Option<&str>, native_roots: bool) -> (String, Vec<String>) {
    crate::linker::native_plan_args(target, native_roots)
}

pub fn compile_module_native(
    llmod: &mut LlModule,
    target: Option<&str>,
    module_prefix: &str,
) -> Result<Vec<u8>> {
    compile_module_native_input(&*llmod, target, module_prefix)
}

pub fn compile_module_native_owned(
    llmod: LlModule,
    target: Option<&str>,
    module_prefix: &str,
) -> Result<Vec<u8>> {
    compile_module_native_input(llmod, target, module_prefix)
}

fn compile_module_native_input(
    input: impl std::borrow::Borrow<LlModule>,
    target: Option<&str>,
    module_prefix: &str,
) -> Result<Vec<u8>> {
    let native_roots = crate::codegen::helpers::native_stack_roots_enabled();
    let (effective_target, args) = plan_for(target, native_roots);
    {
        let context = Context::create();
        let module = build_native_module(&context, input.borrow())?;
        // An owned production input dies here; a borrowed diagnostic/retry
        // input remains available to its caller, including on LLVM refusal.
        drop(input);
        debug_dump(&module, module_prefix);
        // #7982: under the statepoint backends the plan asks for `-S`, so this
        // returns assembler TEXT. It must go through the compact-map rewrite
        // and the assembler before it can be called an object.
        match crate::inprocess::optimize_and_emit_module(
            &module,
            &effective_target,
            &args,
            native_roots,
        ) {
            Ok(pieces) => {
                drop(module);
                drop(context);
                return crate::linker::finish_native_pieces(pieces, &effective_target, &args);
            }
            Err(error) => {
                return Err(error);
            }
        }
    }
}

/// The debug view under native construction: `PERRY_SAVE_LL=<dir>` (which
/// `--trace llvm` sets, #7154) and `PERRY_LLVM_KEEP_IR` both print the
/// CONSTRUCTED module — exactly what LLVM will verify and optimize,
/// including construction-time constant folds — rather than re-rendering
/// the emitter's text. Filenames mirror the text path's so tooling that
/// greps the trace dir keeps working; the `.native` infix says which
/// pipeline produced them.
fn debug_dump(module: &Module<'_>, module_prefix: &str) {
    let keep = std::env::var_os("PERRY_LLVM_KEEP_IR").is_some();
    let save_dir = std::env::var("PERRY_SAVE_LL").ok();
    if !keep && save_dir.is_none() {
        return;
    }
    let printed = module.print_to_string().to_string();
    if let Some(dir) = save_dir {
        let path = format!("{}/{}.native.ll", dir, module_prefix);
        if std::fs::write(&path, &printed).is_ok() {
            eprintln!("[perry-codegen] saved native-construction IR: {path}");
        }
    }
    if keep {
        let path = std::env::temp_dir().join(format!(
            "perry_native_{}_{}.ll",
            module_prefix,
            std::process::id()
        ));
        if std::fs::write(&path, &printed).is_ok() {
            eprintln!(
                "[perry-codegen] kept LLVM IR (native construction): {}",
                path.display()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::module::LlModule;

    #[test]
    fn a_text_body_feeds_the_unit_key_one_line_at_a_time() {
        let text = "define void @f() {\nentry:\n  ret void\n\nnext:\n  unreachable\n}\n";
        let unit = FrozenUnit {
            skeleton: "declare void @f()".into(),
            functions: vec![FrozenFunction {
                name: "f".into(),
                header: "define void @f() {".into(),
                body: FrozenLines::Text(text.into()),
            }],
            function_count: 1,
        };
        let mut fields = Vec::new();
        unit.feed(|bytes| fields.push(bytes.to_vec()));
        let lines = ["entry:", "  ret void", "", "next:", "  unreachable"];
        let mut want: Vec<&[u8]> = vec![b"native", b"declare void @f()", b"f"];
        want.push(b"define void @f() {");
        let count = (lines.len() as u64).to_le_bytes();
        want.push(&count);
        for line in lines {
            want.extend([b"t".as_slice(), line.as_bytes()]);
        }
        assert_eq!(fields, want);
    }

    #[test]
    fn default_unit_workers_are_bounded_and_platform_aware() {
        let n = crate::workers::default_unit_workers();
        if cfg!(target_os = "windows") {
            assert_eq!(
                n, 2,
                "Windows keeps the conservative 2-worker default (#8017)"
            );
        } else {
            let cpus = std::thread::available_parallelism().map_or(1, |p| p.get());
            assert!(
                (1..=cpus).contains(&n),
                "non-Windows default must be in [1, available cores = {cpus}], got {n}"
            );
        }
    }

    use crate::types::{I1, I32, I64, PTR, VOID};

    fn precise_root_fixture(extra_plain_function: bool) -> LlModule {
        precise_root_fixture_for(
            &crate::codegen::default_target_triple(),
            extra_plain_function,
        )
    }

    fn precise_root_fixture_for(triple: &str, extra_plain_function: bool) -> LlModule {
        let mut module = LlModule::new(triple);
        declare_precise_root_helpers(&mut module);
        add_precise_root_function(&mut module, "native_root_diff_fixture");
        if extra_plain_function {
            let plain = module.define_function("native_root_diff_plain", VOID, vec![]);
            plain.create_block("entry").ret_void();
        }
        module
    }

    fn declare_precise_root_helpers(module: &mut LlModule) {
        module.declare_function_with_ret_attrs("js_shadow_frame_enter", PTR, &[I32], "nonnull");
        module.declare_function("js_shadow_frame_pop", VOID, &[I64]);
        module.declare_function("js_shadow_slot_bind", VOID, &[I32, PTR]);
        module.declare_function("js_map_alloc", I64, &[I32]);
        module.declare_function("may_collect", I64, &[]);
    }

    /// One function whose roots live across a collection: its text goes
    /// through the precise-root lowering (`TextFinish`) before LLVM sees it.
    fn add_precise_root_function(module: &mut LlModule, name: &str) {
        let function = module.define_function(name, I64, vec![]);
        function.enable_shadow_frame(0);
        let mut constant_roots = Vec::new();
        let mut dynamic_roots = Vec::new();
        for roots in [&mut constant_roots, &mut dynamic_roots] {
            for _ in 0..8 {
                let root_index = function
                    .reserve_shadow_slot()
                    .expect("native root fixture reserves a precise-root slot");
                let root = function.alloca_entry(I64);
                function.entry_allocas_push_store(I64, "0", &root);
                function.entry_setup_call_void(
                    "js_shadow_slot_bind",
                    &[(I32, &root_index.to_string()), (PTR, &root)],
                );
                roots.push(root);
            }
        }
        let entry = function.create_block("entry");
        // The C-API builder folds this select while whole-module textual IR
        // retains it until SCCP. Both shapes must converge BEFORE
        // RS4GC decides which SSA roots cross the safepoint (#8065).
        for root in &constant_roots {
            let constant = entry.select(
                I1,
                "false",
                I64,
                "9222246136947933188",
                "9222246136947933185",
            );
            entry.store(I64, &constant, root);
        }
        for root in &dynamic_roots {
            let dynamic = entry.call(I64, "js_map_alloc", &[(I32, "0")]);
            entry.store(I64, &dynamic, root);
        }
        let _safepoint = entry.call(I64, "may_collect", &[]);
        // Both values stay live across may_collect. The dynamic one is the
        // positive witness: pre-RS4GC canonicalization must not erase it.
        let mut observed = entry.load(I64, &dynamic_roots[0]);
        for root in constant_roots.iter().chain(dynamic_roots.iter().skip(1)) {
            let value = entry.load(I64, root);
            observed = entry.xor(I64, &observed, &value);
        }
        entry.ret(I64, &observed);
    }

    fn assert_dynamic_root_survives_rs4gc(module: &LlModule, label: &str) {
        let target = crate::codegen::default_target_triple();
        let text_ir = module.to_ir();
        let context = Context::create();
        let native_ir = build_native_module(&context, module)
            .expect("native root witness constructs")
            .print_to_string()
            .to_string();
        for (arm, ir) in [("text", text_ir), ("native", native_ir)] {
            let rewritten = crate::inprocess::statepoint_rewritten_ir(
                &ir,
                &target,
                &format!("{label}_{arm}_root_witness"),
            )
            .unwrap_or_else(|e| panic!("{arm} root witness must run RS4GC: {e:#}"));
            assert!(
                rewritten.contains("\"gc-live\"(ptr addrspace(1)"),
                "{arm} arm lost the positive dynamic root before RS4GC:\n{rewritten}"
            );
            assert!(
                rewritten.contains("gc.relocate"),
                "{arm} arm did not relocate the live dynamic root:\n{rewritten}"
            );
        }
    }

    /// #8583: `optnone` stamped BEFORE `rewrite-statepoints-for-gc` is not a
    /// compile-time escape hatch, it is a rooting bug. The new pass manager
    /// skips `mem2reg`/`sccp` on an `optnone` function while RS4GC (a module
    /// pass keyed on the `gc` attribute) still runs, so the root allocas are
    /// never promoted and the collector never sees them: no `gc-live` operand
    /// bundle, no relocation. A size policy must therefore run AFTER the rewrite.
    #[test]
    fn optnone_before_rs4gc_hides_every_root_from_the_collector() {
        let _native = crate::codegen::helpers::NativeRootsPin::native();
        let module = precise_root_fixture(false);
        let target = crate::codegen::default_target_triple();
        let text_ir = module.to_ir();
        assert!(
            text_ir.contains("gc \"statepoint-example\" {"),
            "fixture must carry the GC strategy:\n{text_ir}"
        );
        // Control: the same fixture without optnone roots and relocates.
        assert_dynamic_root_survives_rs4gc(&module, "optnone_control");

        // LLVM forbids optnone with optsize/minsize. Remove size policy only
        // from this deliberate negative fixture; keep it on the real control.
        let demoted = text_ir
            .replace(" optsize", "")
            .replace(" minsize", "")
            .replace(
                "gc \"statepoint-example\" {",
                "optnone noinline gc \"statepoint-example\" {",
            );
        let rewritten =
            crate::inprocess::statepoint_rewritten_ir(&demoted, &target, "optnone_before_rs4gc")
                .expect("optnone fixture must still run RS4GC");
        assert!(
            !rewritten.contains("\"gc-live\"(ptr addrspace(1)"),
            "an optnone function kept its roots visible to RS4GC, so the pre-rewrite \
             demotion would be sound after all and this test (and the knob's removal) \
             needs revisiting:\n{rewritten}"
        );
        assert!(
            rewritten.contains("= alloca ptr addrspace(1)"),
            "the root allocas should survive unpromoted under optnone:\n{rewritten}"
        );
    }

    /// #8121, emission half. The sibling pair in `inprocess::tests` proves the
    /// LLVM mechanism (RS4GC breaks an unmarked inline-asm barrier, and
    /// `gc-leaf-function` stops it) using hand-written IR, so it would still
    /// pass if Perry stopped emitting the attribute. This asserts the emission
    /// itself, on both paths.
    #[test]
    fn perry_emits_the_loop_barrier_as_a_gc_leaf() {
        let mut module = LlModule::new(crate::codegen::default_target_triple());
        let function = module.define_function("barrier_emission_fixture", VOID, vec![]);
        let entry = function.create_block("entry");
        entry.asm_sideeffect_barrier();
        entry.ret_void();

        let text_ir = module.to_ir();
        assert!(
            text_ir.contains("asm sideeffect"),
            "fixture emitted no barrier, so this proves nothing:\n{text_ir}"
        );
        assert!(
            text_ir.contains(r#"call void asm sideeffect "", ""() "gc-leaf-function""#),
            "text path barrier lost its gc-leaf callsite attribute (#8121):\n{text_ir}"
        );

        let context = Context::create();
        let native_ir = build_native_module(&context, &module)
            .expect("barrier emission fixture constructs")
            .print_to_string()
            .to_string();
        assert!(
            native_ir.contains("asm sideeffect"),
            "native arm emitted no barrier, so this proves nothing:\n{native_ir}"
        );
        assert!(
            native_ir.contains("gc-leaf-function"),
            "native path lost the gc-leaf attribute on the barrier (#8121):\n{native_ir}"
        );
    }

    /// #9050: exercise the exact Apple arm64 hot-TLS instruction through the
    /// migration harness's real verdict: object bytes from text parsing and
    /// native dialect construction must match. The void barrier remains in
    /// the same fixture as a control for the original inline-asm form.
    #[test]
    fn typed_inline_asm_matches_text_object_on_apple_arm64() {
        const TARGET: &str = "arm64-apple-darwin";
        let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
        let mut module = LlModule::new(TARGET);
        let function = module.define_function("read_tpidrro", I64, vec![]);
        let entry = function.create_block("entry");
        entry.emit_raw(
            "%r = call i64 asm sideeffect \"mrs $0, tpidrro_el0\", \"=r\"() \
             \"gc-leaf-function\"",
        );
        entry.emit_raw("call void asm sideeffect \"\", \"\"() \"gc-leaf-function\"");
        entry.ret(I64, "%r");

        let text_ir = module.to_ir();
        assert!(
            text_ir.contains(
                "call i64 asm sideeffect \"mrs $0, tpidrro_el0\", \"=r\"() \
                 \"gc-leaf-function\""
            ),
            "fixture lost the exact hot-TLS inline asm:\n{text_ir}"
        );
        assert!(
            text_ir.contains("call void asm sideeffect \"\", \"\"() \"gc-leaf-function\""),
            "fixture lost the void barrier control:\n{text_ir}"
        );

        let text = crate::linker::compile_ll_to_object(&text_ir, Some(TARGET))
            .expect("trusted text arm emits an Apple arm64 object");
        let native = compile_module_native(&mut module, Some(TARGET), "typed_inline_asm_fixture")
            .expect("native reader emits an Apple arm64 object");
        assert_eq!(
            native, text,
            "typed inline asm must emit byte-identical objects through text and native readers"
        );
    }

    /// #8596: whole-module generated-callee effects must reach both emission
    /// transports. The text path spells the string attribute inline; LLVM's
    /// C API prints it through an attribute group. RS4GC is the final arbiter:
    /// both forms must leave `pure_generated` direct and wrap `may_collect`.
    #[test]
    fn transitive_generated_leaf_calls_match_text_and_native_construction() {
        let _native = crate::codegen::helpers::NativeRootsPin::native();
        let mut module = LlModule::new(crate::codegen::default_target_triple());
        module.declare_function("js_shadow_slot_bind", VOID, &[I32, PTR]);
        module.declare_function("may_collect", VOID, &[]);

        let pure = module.define_function("pure_generated", VOID, vec![]);
        pure.create_block("entry").ret_void();

        let caller = module.define_function("rooted_leaf_caller", VOID, vec![]);
        caller.enable_shadow_frame(0);
        let slot = caller.reserve_shadow_slot().expect("reserve native root");
        let root = caller.alloca_entry(I64);
        caller.entry_allocas_push_store(I64, "0", &root);
        caller.entry_setup_call_void(
            "js_shadow_slot_bind",
            &[(I32, &slot.to_string()), (PTR, &root)],
        );
        let entry = caller.create_block("entry");
        entry.call_void("pure_generated", &[]);
        entry.call_void("may_collect", &[]);
        entry.ret_void();

        let text_ir = module.to_ir();
        let context = Context::create();
        let native_ir = build_native_module(&context, &module)
            .expect("native transitive-leaf witness constructs")
            .print_to_string()
            .to_string();
        assert!(
            text_ir.contains("call void @pure_generated() \"gc-leaf-function\""),
            "text path lost transitive leaf marker:\n{text_ir}"
        );
        assert!(
            native_ir.contains("\"gc-leaf-function\""),
            "native path lost transitive leaf marker:\n{native_ir}"
        );
        let units = module.render_codegen_units(2);
        assert_eq!(units.len(), 2, "fixture must split into two real units");
        assert!(
            units
                .iter()
                .any(|unit| unit.contains("call void @pure_generated() \"gc-leaf-function\"")),
            "split text units lost the whole-module leaf closure:\n{}",
            units.join("\n--- unit ---\n")
        );

        let target = crate::codegen::default_target_triple();
        for (arm, ir) in [("text", text_ir), ("native", native_ir)] {
            let rewritten = crate::inprocess::statepoint_rewritten_ir(
                &ir,
                &target,
                &format!("transitive_leaf_{arm}"),
            )
            .unwrap_or_else(|e| panic!("{arm} transitive-leaf witness failed RS4GC: {e:#}"));
            assert!(
                rewritten.contains("call void @pure_generated()"),
                "{arm} path statepointed a proven leaf call:\n{rewritten}"
            );
            assert!(
                rewritten.lines().any(|line| {
                    line.contains("@llvm.experimental.gc.statepoint")
                        && line.contains("@may_collect")
                }),
                "{arm} path failed to statepoint the collecting control:\n{rewritten}"
            );
        }
    }

    fn compact_gc_map_section_name() -> &'static [u8] {
        if cfg!(target_os = "macos") {
            b"__perry_gcmap"
        } else if cfg!(target_os = "windows") {
            b".pgcmap"
        } else {
            b".perry_gcmap"
        }
    }

    /// v9 keeps a function's records in a section of their own.
    fn compact_gc_records_section_name() -> &'static [u8] {
        if cfg!(target_os = "macos") {
            b"__perry_gcrec"
        } else if cfg!(target_os = "windows") {
            b".pgcrec"
        } else {
            b".perry_gcrec"
        }
    }

    fn object_contains(object: &[u8], needle: &[u8]) -> bool {
        object.windows(needle.len()).any(|window| window == needle)
    }

    fn assert_compact_gc_map(object: &[u8], label: &str) {
        let section_name = compact_gc_map_section_name();
        assert!(
            object_contains(object, section_name),
            "{label} object has no compact GC-map section"
        );
        assert!(
            object_contains(object, compact_gc_records_section_name()),
            "{label} compact GC-map section has no records payload"
        );
    }

    fn assert_no_compact_gc_map(object: &[u8], label: &str) {
        assert!(
            !object_contains(object, compact_gc_map_section_name()),
            "{label} shadow-stack object unexpectedly has a compact GC-map section"
        );
        assert!(
            !object_contains(object, compact_gc_records_section_name()),
            "{label} shadow-stack object unexpectedly has a compact GC-map payload"
        );
    }

    fn compile_text_units_on_producer(units: &[String]) -> Vec<u8> {
        let objects = units
            .iter()
            .map(|unit| {
                crate::linker::compile_ll_to_object(unit, None)
                    .expect("trusted text unit emits an object")
            })
            .collect::<Vec<_>>();
        crate::linker::merge_unit_objects(&objects).expect("trusted text units partial-link")
    }

    #[test]
    fn owned_native_construction_matches_borrowed_object() {
        let _native = crate::codegen::helpers::NativeRootsPin::native();
        let mut borrowed = precise_root_fixture(false);
        let expected = compile_module_native(&mut borrowed, None, "owned_native_fixture")
            .expect("borrowed input emits");
        let actual =
            compile_module_native_owned(precise_root_fixture(false), None, "owned_native_fixture")
                .expect("owned input emits");
        assert_eq!(
            actual, expected,
            "releasing the input must preserve object bytes"
        );
    }

    #[test]
    fn instruction_budget_never_switches_the_rooting_backend() {
        let _native = crate::codegen::helpers::NativeRootsPin::native();
        let mut module = precise_root_fixture(false);
        let before = module.to_ir();
        let error = crate::inprocess::with_test_rs4gc_budget(1, || {
            compile_module_native(&mut module, None, "statepoint_budget_fixture")
        })
        .expect_err("the instruction budget must fail closed");
        assert!(error.to_string().contains("mandatory statepoint rooting"));
        assert_eq!(
            before,
            module.to_ir(),
            "a budget refusal must not mutate root lowering"
        );
        assert!(before.contains("gc \"statepoint-example\""));
        assert!(!before.contains("call ptr @js_shadow_frame_enter"));
    }

    #[test]
    fn native_construction_lowers_precise_roots_before_rs4gc() {
        let _native = crate::codegen::helpers::NativeRootsPin::native();
        let mut module = precise_root_fixture(false);

        let text_ir = module.to_ir();
        assert!(
            text_ir.contains("alloca ptr addrspace(1)"),
            "control arm must demonstrably lower a precise root:\n{text_ir}"
        );
        assert!(
            !text_ir.contains("call void @js_shadow_slot_bind"),
            "native-root lowering must consume the shadow-stack bind:\n{text_ir}"
        );
        assert_dynamic_root_survives_rs4gc(&module, "direct");

        let text = crate::linker::compile_ll_to_object(&text_ir, None)
            .expect("trusted text arm emits an object");
        let native = compile_module_native(&mut module, None, "native_root_diff_fixture")
            .expect("direct native arm emits an object");
        assert_eq!(
            native, text,
            "a mapped function must be byte-identical after both arms run RS4GC; \
             a behavior-only check is vacuous until a collection"
        );
    }

    #[test]
    fn split_native_construction_lowers_precise_roots_before_rs4gc() {
        let _native = crate::codegen::helpers::NativeRootsPin::native();
        let text_module = precise_root_fixture(true);
        assert_dynamic_root_survives_rs4gc(&text_module, "split");
        let units = text_module.render_codegen_units(2);
        assert_eq!(units.len(), 2, "fixture must exercise two real units");
        // Compile the trusted units sequentially on this pinned producer
        // thread. Going through compile_units_to_object here made the control
        // machine-dependent: on a high-core host it spawned workers too, both
        // arms lost the same thread-local decision, and byte equality passed
        // while BOTH objects omitted the map (#8070).
        let text = compile_text_units_on_producer(&units);
        assert_compact_gc_map(&text, "trusted text");

        let mut native_module = precise_root_fixture(true);
        let native = compile_module_units_native(
            &mut native_module,
            2,
            None,
            "split_native_root_diff_fixture",
        )
        .expect("direct native units emit and partial-link");
        assert_compact_gc_map(&native, "split native");
        assert_eq!(
            native, text,
            "split native units must freeze finalized precise-root IR, not \
             pre-lowered shadow-slot calls"
        );
    }

    /// Native construction builds the same numbered metadata as the text
    /// path: buffer `!alias.scope`/`!noalias` lists, a latch's `!llvm.loop`
    /// region ID, the byte-view admission mark: dropping them would cost a big split
    /// module (native by default) its alias facts and its region loops.
    #[test]
    fn native_construction_builds_the_text_paths_numbered_metadata() {
        let mut module = LlModule::new(crate::codegen::default_target_triple());
        let mut scopes = module.buffer_alias_scope_allocator();
        let (a, b) = (scopes.allocate(), scopes.allocate());
        module.commit_buffer_alias_scopes(scopes);
        {
            let f = module.define_function(
                "region_loops",
                VOID,
                vec![
                    (PTR, "%p".to_string()),
                    (PTR, "%q".to_string()),
                    (I1, "%ok".to_string()),
                ],
            );
            let entry = f.create_block("entry").label.clone();
            let fast_label = f.create_block("fast").label.clone();
            let orig_label = f.create_block("orig").label.clone();
            let exit_label = f.create_block("exit").label.clone();
            fn block<'f>(
                f: &'f mut crate::function::LlFunction,
                label: &str,
            ) -> &'f mut crate::block::LlBlock {
                f.blocks_mut()
                    .into_iter()
                    .find(|b| b.label == label)
                    .unwrap()
            }
            block(f, &entry).cond_br_byte_view_version("%ok", &fast_label, &orig_label);
            let fast = block(f, &fast_label);
            fast.emit_raw(format!(
                "%x = load i8, ptr %p, align 1{}",
                crate::expr::buffer_alias_metadata_suffix(a)
            ));
            fast.emit_raw(format!(
                "store i8 %x, ptr %q, align 1{}",
                crate::expr::buffer_alias_metadata_suffix(b)
            ));
            fast.emit_raw("%c = load i1, ptr %p, align 1");
            fast.cond_br_latch(
                "%c",
                &fast_label,
                &exit_label,
                crate::inst::LoopTag::for_loop(Some("blur".to_string()), false),
            );
            let orig = block(f, &orig_label);
            orig.emit_raw("%d = load i1, ptr %q, align 1");
            orig.cond_br_latch(
                "%d",
                &orig_label,
                &exit_label,
                crate::inst::LoopTag::for_loop(Some("blur".to_string()), true),
            );
            block(f, &exit_label).ret_void();
        }
        crate::codegen::helpers::emit_buffer_alias_metadata(&mut module);
        module.number_loop_metadata();

        let print = |m: &Module<'_>| {
            let text = m.print_to_string().to_string();
            let mut keep = Vec::new();
            let mut in_fn = false;
            for line in text.lines() {
                in_fn |= line.starts_with("define ");
                if in_fn || line.starts_with('!') {
                    keep.push(line.to_string());
                }
                if line == "}" {
                    in_fn = false;
                }
            }
            keep.join("\n")
        };
        let text_ctx = Context::create();
        let text_module =
            crate::inprocess::parse_ir_text(&text_ctx, &module.to_ir(), "metadata_text")
                .expect("text arm parses");
        let native_ctx = Context::create();
        let native_module =
            build_native_module(&native_ctx, &module).expect("native arm constructs");
        native_module
            .verify()
            .unwrap_or_else(|e| panic!("verifier rejected native module:\n{}", e.to_string()));
        let (text, native) = (print(&text_module), print(&native_module));
        for needle in [
            "!alias.scope !",
            "!noalias !",
            "!llvm.loop !",
            "!perry.byte_view.version !",
            "distinct !{",
            "!\"perry.region\", !\"",
            "!\"perry.byte_view.fallback\"",
        ] {
            assert!(text.contains(needle), "fixture lost `{needle}`:\n{text}");
        }
        assert_eq!(
            text.matches("!llvm.loop !").count(),
            2,
            "each latch keeps its own loop ID:\n{text}"
        );
        assert_eq!(
            native, text,
            "native construction must build the text path's metadata"
        );
    }

    /// #8087: the same construction-path comparison, pinned to an **ELF**
    /// target rather than the host's.
    ///
    /// The three sibling tests above ran only against the host triple, so on a
    /// macOS developer machine they exercised Mach-O exclusively — and Mach-O
    /// records no `STT_FILE` symbol. That is precisely why a module-name
    /// difference that made all of them fail on the Linux runner was invisible
    /// locally for two days. Naming the object format explicitly keeps this
    /// check honest on every host.
    #[test]
    fn native_and_text_arms_agree_on_an_elf_target() {
        const ELF_TRIPLE: &str = "x86_64-unknown-linux-gnu";
        let _native = crate::codegen::helpers::NativeRootsPin::native();
        let mut module = precise_root_fixture_for(ELF_TRIPLE, false);

        let text = crate::linker::compile_ll_to_object(&module.to_ir(), Some(ELF_TRIPLE))
            .expect("trusted text arm emits an ELF object");
        let native =
            compile_module_native(&mut module, Some(ELF_TRIPLE), "native_root_elf_fixture")
                .expect("direct native arm emits an ELF object");

        assert_eq!(
            &text[..4],
            b"\x7fELF",
            "fixture must actually produce ELF, or this test proves nothing"
        );
        assert_eq!(
            native, text,
            "native and text construction must emit byte-identical ELF objects; \
             a difference here is a recorded-name or lowering divergence (#8087)"
        );
    }

    #[test]
    fn split_native_construction_propagates_shadow_backend_to_workers() {
        let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
        let text_module = precise_root_fixture(true);
        let text_ir = text_module.to_ir();
        assert!(
            text_ir.contains("call void @js_shadow_slot_bind"),
            "negative control must demonstrably use the shadow-stack lowering:\n{text_ir}"
        );
        assert!(
            !text_ir.contains("alloca ptr addrspace(1)"),
            "negative control must not contain native-stack root allocas:\n{text_ir}"
        );
        let units = text_module.render_codegen_units(2);
        assert_eq!(units.len(), 2, "fixture must exercise two real units");
        let text = compile_text_units_on_producer(&units);
        assert_no_compact_gc_map(&text, "trusted text");

        let mut native_module = precise_root_fixture(true);
        let native = compile_module_units_native(
            &mut native_module,
            2,
            None,
            "split_shadow_root_diff_fixture",
        )
        .expect("direct shadow-stack native units emit and partial-link");
        assert_no_compact_gc_map(&native, "split native");
        assert_eq!(
            native, text,
            "split native workers must preserve the producer's shadow-stack backend decision"
        );
    }

    /// A module whose first function is far larger than the rest, so the
    /// largest-first partition puts it alone in unit 0 and it finishes LAST
    /// whenever more than one worker runs.
    fn uneven_units_fixture() -> LlModule {
        let mut module = LlModule::new(crate::codegen::default_target_triple());
        declare_precise_root_helpers(&mut module);
        module.declare_function("consume", I64, &[I64]);
        let big = module.define_function("uneven_fixture_big", I64, vec![(I64, "%a".to_string())]);
        let entry = big.create_block("entry");
        let mut acc = "%a".to_string();
        for i in 0..4000 {
            let mixed = entry.xor(I64, &acc, &(i * 7919 + 1).to_string());
            let called = entry.call(I64, "consume", &[(I64, &mixed)]);
            acc = entry.add(I64, &called, &acc);
        }
        entry.ret(I64, &acc);
        for f in 0..11 {
            let small = module.define_function(
                format!("uneven_fixture_small_{f}"),
                I64,
                vec![(I64, "%a".to_string())],
            );
            let entry = small.create_block("entry");
            let v = entry.add(I64, "%a", &f.to_string());
            entry.ret(I64, &v);
        }
        // Bodies the unit layout finishes on its text workers.
        for f in 0..6 {
            add_precise_root_function(&mut module, &format!("uneven_fixture_roots_{f}"));
        }
        module
    }

    /// The merged object must not depend on how many unit workers ran or in
    /// which order they finished. One worker finishes units (and the texts of
    /// the precise-root bodies) in index order; six finish the big unit 0
    /// last. Every count must also equal the trusted text units compiled one
    /// at a time on this thread.
    #[test]
    fn split_units_merge_identically_for_any_worker_count() {
        let _native = crate::codegen::helpers::NativeRootsPin::native();
        let text_module = uneven_units_fixture();
        let units = text_module.render_codegen_units(6);
        assert_eq!(units.len(), 6, "fixture must exercise six real units");
        let text = compile_text_units_on_producer(&units);

        let mut objects = Vec::new();
        for workers in [1, 6, 3] {
            let mut module = uneven_units_fixture();
            let object = compile_module_units_native_with_workers(
                &mut module,
                6,
                None,
                "uneven_units_fixture",
                workers,
            )
            .expect("split native units emit and partial-link");
            objects.push((workers, object));
        }
        for (workers, object) in &objects {
            assert_eq!(
                object, &text,
                "{workers} unit worker(s) must merge the same object as the \
                 trusted sequential text units"
            );
        }
    }

    #[test]
    fn split_units_emit_and_merge_init_body_pointer_constant() {
        // Production webpack modules are large enough to use split native
        // codegen. Every non-entry module's guard passes `__init_body` to the
        // exception boundary as an i64 constant expression. Keep the callee
        // and wrapper in separate units so this covers declaration lookup,
        // relocatable ptrtoint construction, object emission, and the partial
        // link -- a parse-only test would miss the production-graph failure
        // tracked in #8057.
        let mut module = LlModule::new(crate::codegen::default_target_triple());
        module.declare_function("js_run_module_init_catching", VOID, &[I64]);

        let body = module.define_function("fixture_js__init_body", VOID, vec![]);
        body.create_block("entry").ret_void();

        let wrapper = module.define_function("fixture_js__init", VOID, vec![]);
        let entry = wrapper.create_block("entry");
        entry.call_void(
            "js_run_module_init_catching",
            &[(I64, "ptrtoint (ptr @fixture_js__init_body to i64)")],
        );
        entry.ret_void();

        let object =
            compile_module_units_native(&mut module, 2, None, "split_ptrtoint_init_body_fixture")
                .expect("split native units must emit and partial-link");
        assert!(
            !object.is_empty(),
            "merged object must contain emitted code"
        );
    }
}

/// Differential harness: text-parsed arm vs natively-built arm, same LLVM,
/// same plan. The verdict is **emitted object bytes** — the C-API builder
/// constant-folds at construction (`zext i1 false`, `select i1 false, ...`),
/// so pre-optimization prints legitimately differ in a way that vanishes
/// under the pass pipeline; byte-compared objects are the ground truth (the
/// same methodology that proved the Phase 0 transport byte-identical).
/// Returns the text arm's object (the trusted reference) so a diff run is
/// safe for real builds while surfacing every divergence.
pub fn compile_module_diff(
    llmod: &mut LlModule,
    target: Option<&str>,
    module_prefix: &str,
) -> Result<Vec<u8>> {
    {
        match compile_module_diff_once(llmod, target, module_prefix) {
            Ok(bytes) => return Ok(bytes),
            Err(error) => {
                return Err(error);
            }
        }
    }
}

fn compile_module_diff_once(
    llmod: &LlModule,
    target: Option<&str>,
    module_prefix: &str,
) -> Result<Vec<u8>> {
    let text = llmod.to_ir();
    let ctx_text = Context::create();
    let m_text = crate::inprocess::parse_ir_text(&ctx_text, &text, "perry_native_module")?;
    let native_roots = crate::codegen::helpers::native_stack_roots_enabled();
    let (effective_target, args) = plan_for(target, native_roots);

    let ctx_native = Context::create();
    let native = build_native_module(&ctx_native, llmod);
    match native {
        Err(e) => {
            eprintln!("perry: [ir-diff] native construction FAILED (text arm still used): {e:#}");
            let pieces = crate::inprocess::optimize_and_emit_module(
                &m_text,
                &effective_target,
                &args,
                native_roots,
            )?;
            crate::linker::finish_native_pieces(pieces, &effective_target, &args)
        }
        Ok(m_native) => {
            debug_dump(&m_native, module_prefix);
            // Capture pre-opt prints BEFORE optimization mutates the modules;
            // they are the localization artifact when bytes mismatch.
            let dump_dir = std::env::var("PERRY_LLVM_DIFF_DIR").ok();
            let (pre_text, pre_native) = if dump_dir.is_some() {
                (
                    m_text.print_to_string().to_string(),
                    m_native.print_to_string().to_string(),
                )
            } else {
                (String::new(), String::new())
            };
            let bytes_native = crate::inprocess::optimize_and_emit_module(
                &m_native,
                &effective_target,
                &args,
                native_roots,
            )?;
            let bytes_text = crate::inprocess::optimize_and_emit_module(
                &m_text,
                &effective_target,
                &args,
                native_roots,
            )?;
            if bytes_text == bytes_native {
                eprintln!(
                    "perry: [ir-diff] OK — native and text arms emit byte-identical objects \
                     ({} bytes)",
                    bytes_text.iter().map(Vec::len).sum::<usize>()
                );
            } else {
                eprintln!(
                    "perry: [ir-diff] MISMATCH — object bytes differ (text {} vs native {}); \
                     set PERRY_LLVM_DIFF_DIR to dump both arms' pre-opt IR",
                    bytes_text.iter().map(Vec::len).sum::<usize>(),
                    bytes_native.iter().map(Vec::len).sum::<usize>()
                );
                if let Some(dir) = &dump_dir {
                    let _ = std::fs::create_dir_all(dir);
                    let _ = std::fs::write(format!("{dir}/text_arm.ll"), &pre_text);
                    let _ = std::fs::write(format!("{dir}/native_arm.ll"), &pre_native);
                    let _ = std::fs::write(format!("{dir}/text_arm.o"), bytes_text.concat());
                    let _ = std::fs::write(format!("{dir}/native_arm.o"), bytes_native.concat());
                    eprintln!("perry: [ir-diff] arms dumped under {dir}");
                }
            }
            // The verdict above is over the bytes LLVM emitted, which under
            // the statepoint plan (`-S`) are assembly. The RETURNED artifact
            // still has to be an object, or the link dies with `ld: unknown
            // file type` (#7982) — the diff arm shared the native arm's bug
            // and was never reached in CI, because the native arm failed
            // first.
            crate::linker::finish_native_pieces(bytes_text, &effective_target, &args)
        }
    }
}

/// The `define ... {` line for `f`, delegated to the single renderer
/// [`crate::function::LlFunction::define_header`].
///
/// **#7982 — one renderer, not a copy of `to_ir`'s header.** A copy drifts and silently
/// lacks attributes such as `"frame-pointer"="non-leaf"` and `gc "statepoint-example"`.
/// Missing the GC strategy means RS4GC never runs on a natively-constructed module: it
/// verifies, links and executes correctly on any program that does not collect, while
/// having **no precise roots at all** — #7332's shape, invisible to a behaviour-parity
/// smoke arm by construction.
///
/// With one renderer, the next attribute added to the header reaches both paths.
fn synth_define_header(f: &crate::function::LlFunction, force_external: bool) -> String {
    f.define_header(force_external)
}
