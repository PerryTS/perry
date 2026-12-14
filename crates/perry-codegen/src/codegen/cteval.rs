//! Compile-time evaluation of pure module top-level code (CTEVAL), P1a: the
//! candidate set and the runner unit.
//!
//! For a program CTEVAL applies to (on by default, `PERRY_CTEVAL=0` is off;
//! perry `commands/compile/cteval.rs` `start`) the driver installs a [`Collector`]; every module's
//! codegen records the references of its finished functions and globals. The
//! driver then [`solve`]s the candidate set: a module whose init reaches only
//! runtime entries the runtime declares (`cteval!`, perry-runtime-manifest
//! `cteval`), defines no class, and whose imports are candidates. The runner
//! unit ([`runner_ll`]) calls the candidates' inits in program order and hands
//! their module globals to `js_cteval_cut`, which captures the values those
//! roots reach. Undeclared entries trip: nothing is allowed by omission.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use anyhow::{bail, Result};
use perry_runtime_manifest::cteval::Class;

/// How a compile asked for CTEVAL (`PERRY_CTEVAL` while compiling).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// `PERRY_CTEVAL=0`: never.
    Off,
    /// Unset (or empty): on for every program it applies to, quietly. The
    /// driver keeps it off when the installation has no runner archives.
    Default,
    /// Any other value: on, with the summary on stderr and the reports
    /// beside the executable; missing runner archives are an error.
    Explicit,
}

/// The mode of this compile.
pub fn mode() -> Mode {
    match std::env::var_os("PERRY_CTEVAL") {
        None => Mode::Default,
        Some(v) if v.is_empty() => Mode::Default,
        Some(v) if v == "0" => Mode::Off,
        Some(_) => Mode::Explicit,
    }
}

/// CTEVAL not switched off. Whether a program gets it is the driver's
/// decision: codegen asks [`session_active`], never this.
pub fn enabled() -> bool {
    mode() != Mode::Off
}

/// The driver installed a collector for this program: its non-entry modules
/// get weak globals and an attach flag. A program CTEVAL does not apply to
/// compiles exactly as with `PERRY_CTEVAL=0`.
pub fn session_active() -> bool {
    active().is_some()
}

/// The symbol of the generated runner the entry hands to `js_cteval_enter`.
pub const RUNNER: &str = "perry_cteval_runner";

/// The attach flag of module `prefix`: every non-entry module of a
/// `PERRY_CTEVAL` build defines it weak, zero; the image unit defines it one
/// for an imaged module. A set flag makes the module's init skip its
/// statements: its globals already hold the image.
pub fn attach_flag(prefix: &str) -> String {
    format!("perry_cteval_attach_{prefix}")
}

/// What one module's codegen recorded.
#[derive(Clone, Debug, Default)]
pub struct Unit {
    pub prefix: String,
    pub entry: bool,
    pub deferred: bool,
    pub has_classes: bool,
    /// Defined function or global -> the symbols its executable lines (or its
    /// initializer) reference.
    pub refs: Vec<(String, Vec<String>)>,
    /// The entry's module init order (non-entry prefixes); empty elsewhere.
    pub init_order: Vec<String>,
    /// The data symbols the module declares `external` (defined elsewhere).
    pub data: Vec<String>,
}

impl Unit {
    fn init(&self) -> String {
        format!("{}__init", self.prefix)
    }

    /// The module globals (`perry_global_<prefix>__<id>`): the roots of the capture.
    pub fn module_globals(&self) -> Vec<String> {
        let head = format!("perry_global_{}__", self.prefix);
        let mut out: Vec<String> = self
            .refs
            .iter()
            .filter(|(s, _)| {
                s.strip_prefix(&head)
                    .is_some_and(|id| id.bytes().all(|b| b.is_ascii_digit()))
            })
            .map(|(s, _)| s.clone())
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

#[derive(Default)]
pub struct Collector {
    units: Mutex<Vec<Unit>>,
}

impl Collector {
    pub fn units(&self) -> Vec<Unit> {
        self.units.lock().unwrap().clone()
    }
}

static ACTIVE: Mutex<Option<Arc<Collector>>> = Mutex::new(None);

pub struct Scope;
impl Drop for Scope {
    fn drop(&mut self) {
        *ACTIVE.lock().unwrap() = None;
    }
}

pub fn install(c: Arc<Collector>) -> Result<Scope> {
    let mut a = ACTIVE.lock().unwrap();
    if a.is_some() {
        bail!("cteval collector already active in this compiler process");
    }
    *a = Some(c);
    Ok(Scope)
}

pub(crate) fn active() -> Option<Arc<Collector>> {
    ACTIVE.lock().unwrap().clone()
}

/// The builtins the runtime declares pure by realm path
/// (`cteval!(pure: Set.prototype.add)`): the dispatch gate admits them.
pub fn pure_builtins() -> Vec<&'static str> {
    perry_realm_table::CTEVAL_ENTRIES
        .iter()
        .filter(|(s, c)| s.contains('.') && *c == Class::Pure)
        .map(|(s, _)| *s)
        .collect()
}

/// The function-info symbol of every builtin declared pure: the realm
/// declaration of that path names it. A declared path the realm does not
/// declare as a native function is a broken declaration.
pub fn pure_builtin_infos() -> Vec<String> {
    pure_builtins()
        .into_iter()
        .map(|path| {
            crate::realm_manifest::REALM
                .iter()
                .find(|e| e.name == path)
                .and_then(|e| {
                    serde_json::from_str::<perry_hir::realm_manifest::RealmDeclaration>(e.facts)
                        .ok()
                })
                .and_then(|d| d.info_symbol)
                .unwrap_or_else(|| {
                    panic!("cteval!(pure: {path}): no realm native function of that name")
                })
        })
        .collect()
}

/// The `dispatch` entries: the runner link wraps each with the runtime's
/// gate (`-Wl,--wrap=<entry>`).
pub fn dispatch_entries() -> Vec<&'static str> {
    perry_realm_table::CTEVAL_ENTRIES
        .iter()
        .filter(|(_, c)| *c == Class::Dispatch)
        .map(|(s, _)| *s)
        .collect()
}

/// The class the runtime declares for `symbol` (`cteval!`); `None` trips.
/// LLVM intrinsics are no runtime entries: they are operations on their
/// operands (`llvm.*`, and the C memory primitives LLVM lowers them to).
pub fn declared(symbol: &str) -> Option<Class> {
    if is_intrinsic(symbol) {
        return Some(Class::Pure);
    }
    perry_realm_table::cteval_class(symbol)
}

/// A data symbol the compiler itself emits (`perry_` names: class key lists,
/// static seeds, literal pools, image strings; the bounds of its sections),
/// defined in a unit of its own rather than a module unit. Its contents are fixed at link or written by a
/// module prologue, which an attached module runs as well.
pub fn compiler_data(symbol: &str) -> bool {
    (symbol.starts_with("perry_") && !symbol.starts_with("perry_global_"))
        || symbol.starts_with("__start_perry_")
        || symbol.starts_with("__stop_perry_")
}

/// An LLVM intrinsic or the libc memory primitive an intrinsic lowers to.
pub fn is_intrinsic(symbol: &str) -> bool {
    symbol.starts_with("llvm.") || matches!(symbol, "memcpy" | "memmove" | "memset")
}

/// A class HIR synthesises for a literal's shape (an object literal's
/// `__AnonShape_*`, a declared-keys record): no members, no heritage, so no
/// class registration of its own. Only a written class disqualifies.
pub fn shape_only(c: &perry_hir::Class) -> bool {
    c.is_declared_keys_record()
        || (c.name.starts_with("__AnonShape_")
            && c.extends.is_none()
            && c.extends_name.is_none()
            && c.extends_expr.is_none()
            && c.native_extends.is_none()
            && c.methods.is_empty()
            && c.getters.is_empty()
            && c.setters.is_empty()
            && c.static_fields.is_empty()
            && c.static_methods.is_empty()
            && c.computed_members.is_empty()
            && c.decorators.is_empty())
}

/// `@`-references of one IR line, skipping string literals.
fn at_refs(line: &str, out: &mut Vec<String>) {
    out.extend(super::reach_report::tokens(line, b'@'));
}

/// Records the finished functions and globals of one module.
pub(crate) fn capture(
    c: &Collector,
    prefix: &str,
    entry: bool,
    deferred: bool,
    has_classes: bool,
    init_order: &[String],
    llmod: &crate::module::LlModule,
) {
    let mut refs = Vec::new();
    let mut data = Vec::new();
    for f in llmod.diagnostic_functions() {
        let mut lines = Vec::new();
        f.for_each_final_line::<std::convert::Infallible>(&mut |l| {
            lines.push(l.to_owned());
            Ok(())
        })
        .unwrap();
        refs.push((
            f.name.clone(),
            super::reach_report::executable_references(&lines),
        ));
    }
    // Globals from the module's IR: named constants and rodata live outside
    // its `globals` list.
    let ir = llmod.to_ir();
    {
        for line in ir.lines() {
            if !line.starts_with('@') {
                continue;
            }
            let line = line.trim();
            if let Some((lhs, rhs)) = line.strip_prefix('@').and_then(|l| l.split_once(" = ")) {
                let name = lhs.trim().trim_matches('"').to_owned();
                // A declaration defines nothing: the symbol is another
                // unit's (a module's, the compiler's static data, the
                // runtime's), and reaching it is classified in `solve`.
                let rhs_t = rhs.trim_start();
                if rhs_t.starts_with("external ") || rhs_t.starts_with("extern_weak ") {
                    data.push(name);
                    continue;
                }
                let mut r = Vec::new();
                at_refs(rhs, &mut r);
                refs.push((name, r));
            }
        }
    }
    c.units.lock().unwrap().push(Unit {
        prefix: prefix.to_owned(),
        entry,
        deferred,
        has_classes,
        refs,
        init_order: init_order.to_vec(),
        data,
    });
}

/// One module's verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub prefix: String,
    pub candidate: bool,
    /// Why not: `entry`, `class`, `no-init`, `trip:<entries>`, `dep:<prefixes>`.
    /// A deferred module (a dynamic `import()` target) is a candidate like
    /// any other: its lazy init attaches when it fires.
    pub reason: String,
    /// The runtime entries its init reaches (declared or not).
    pub entries: BTreeSet<String>,
    pub deps: Vec<String>,
}

/// The candidate set. Reach runs from `<p>__init_body` over every defined
/// symbol of the program (not into another module's `__init`: that is the
/// dependency edge, read from `<p>__init_evaluate`). A reached symbol no
/// unit defines is a runtime entry and must be declared, or static data the
/// compiler emits outside the module units ([`compiler_data`]).
pub fn solve(units: &[Unit], class_of: &dyn Fn(&str) -> Option<Class>) -> Vec<Verdict> {
    let mut defs: HashMap<&str, &[String]> = HashMap::new();
    for u in units {
        for (s, r) in &u.refs {
            defs.entry(s.as_str()).or_insert(r.as_slice());
        }
    }
    let data: std::collections::HashSet<&str> = units
        .iter()
        .flat_map(|u| u.data.iter().map(String::as_str))
        .collect();
    let class_of = |e: &str| {
        if data.contains(e) && compiler_data(e) {
            Some(Class::Static)
        } else {
            class_of(e)
        }
    };
    let inits: BTreeSet<String> = units.iter().map(Unit::init).collect();
    let mut out: Vec<Verdict> = Vec::new();
    for u in units {
        let root = format!("{}__init_body", u.prefix);
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut entries = BTreeSet::new();
        let mut work: Vec<&str> = Vec::new();
        if let Some((k, _)) = defs.get_key_value(root.as_str()) {
            seen.insert(k);
            work.push(k);
        }
        while let Some(s) = work.pop() {
            for r in defs.get(s).copied().unwrap_or(&[]) {
                if inits.contains(r) {
                    continue;
                }
                match defs.get_key_value(r.as_str()) {
                    Some((k, _)) => {
                        if seen.insert(k) {
                            work.push(k);
                        }
                    }
                    None => {
                        entries.insert(r.clone());
                    }
                }
            }
        }
        let deps: Vec<String> = defs
            .get(format!("{}__init_evaluate", u.prefix).as_str())
            .copied()
            .unwrap_or(&[])
            .iter()
            .filter(|r| inits.contains(*r) && **r != u.init())
            .map(|r| r.trim_end_matches("__init").to_owned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        // `dispatch` reaches realm natives by value: allowed, because the
        // runner link wraps it with the runtime's gate, which trips the
        // module at run time unless the native is declared (DESIGN s3).
        let trips: Vec<&str> = entries
            .iter()
            .filter(|e| {
                !matches!(
                    class_of(e),
                    Some(Class::Pure | Class::Static | Class::Dispatch)
                )
            })
            .map(String::as_str)
            .collect();
        let reason = if u.entry {
            "entry".to_owned()
        } else if u.has_classes {
            "class".to_owned()
        } else if !defs.contains_key(root.as_str()) {
            "no-init".to_owned()
        } else if !trips.is_empty() {
            format!("trip:{}", trips.join(","))
        } else {
            String::new()
        };
        out.push(Verdict {
            prefix: u.prefix.clone(),
            candidate: reason.is_empty(),
            reason,
            entries,
            deps,
        });
    }
    // An import that is not a candidate disqualifies.
    let mut changed = true;
    while changed {
        changed = false;
        let ok: BTreeMap<String, bool> = out
            .iter()
            .map(|v| (v.prefix.clone(), v.candidate))
            .collect();
        for v in out.iter_mut().filter(|v| v.candidate) {
            let bad: Vec<&str> = v
                .deps
                .iter()
                .filter(|d| !ok.get(*d).copied().unwrap_or(false))
                .map(String::as_str)
                .collect();
            if !bad.is_empty() {
                v.candidate = false;
                v.reason = format!("dep:{}", bad.join(","));
                changed = true;
            }
        }
    }
    out
}

/// The candidates in program init order (the entry's order; any candidate the
/// order omits follows, by prefix).
pub fn ordered(units: &[Unit], verdicts: &[Verdict]) -> Vec<String> {
    let cand: BTreeSet<&str> = verdicts
        .iter()
        .filter(|v| v.candidate)
        .map(|v| v.prefix.as_str())
        .collect();
    let order = units
        .iter()
        .find(|u| u.entry)
        .map(|u| u.init_order.clone())
        .unwrap_or_default();
    let mut out: Vec<String> = order
        .into_iter()
        .filter(|p| cand.contains(p.as_str()))
        .collect();
    let have: BTreeSet<String> = out.iter().cloned().collect();
    out.extend(
        cand.iter()
            .filter(|p| !have.contains(**p))
            .map(|p| p.to_string()),
    );
    out
}

/// A word of an image cell or a module global, as the image unit writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageWord {
    /// Bits stored as they are.
    Bits(u64),
    /// The user address of image cell `index`, plus `tag`.
    Cell { index: u32, tag: u64 },
    /// `symbol + offset`, plus `tag`: a place in the binary.
    Symbol {
        symbol: String,
        offset: u64,
        tag: u64,
    },
}

/// One captured cell to emit.
#[derive(Clone, Debug)]
pub struct ImageCell {
    /// The cell's index in the image (its symbol).
    pub index: u32,
    pub obj_type: u8,
    pub reserved: u16,
    /// The whole cell, header included; slot words are zero.
    pub bytes: Vec<u8>,
    pub slots: Vec<(u32, ImageWord)>,
    /// The imaged module whose roots reach it first: its attach flag is the
    /// cell's ELF owner.
    pub module: String,
}

/// One imaged module: its prefix and its module globals with their values.
#[derive(Clone, Debug)]
pub struct ImagedModule {
    pub prefix: String,
    pub globals: Vec<(String, ImageWord)>,
}

fn cell_symbol(index: u32) -> String {
    format!("perry_cteval_cell_{index}")
}

fn image_slot(w: &ImageWord) -> super::realm_image::Slot {
    use super::realm_image::Slot;
    match w {
        ImageWord::Bits(b) => Slot::Bits(*b),
        ImageWord::Cell { index, tag } => Slot::Cell(cell_symbol(*index), *tag),
        ImageWord::Symbol {
            symbol,
            offset,
            tag,
        } => Slot::Address {
            symbol: symbol.clone(),
            offset: *offset,
            tag: *tag,
        },
    }
}

/// The image unit: per imaged module its attach flag (one) and its module
/// globals with their image values, then every cell through the realm image
/// emitters (`realm_image::captured`). Symbols the words name are declared.
pub fn image_ll(cells: &[ImageCell], modules: &[ImagedModule], triple: &str) -> String {
    use super::realm_image::{captured, Slot};
    let mut llmod = crate::module::LlModule::new(triple.to_owned());
    let mut externs: BTreeSet<String> = BTreeSet::new();
    let mut note = |w: &ImageWord| {
        if let ImageWord::Symbol { symbol, .. } = w {
            externs.insert(symbol.clone());
        }
    };
    for m in modules {
        m.globals.iter().for_each(|(_, w)| note(w));
    }
    for c in cells {
        c.slots.iter().for_each(|(_, w)| note(w));
    }
    for s in &externs {
        llmod.add_raw_global(format!(
            "@{} = external global i8",
            super::realm_image::llvm_identifier(s)
        ));
    }
    for m in modules {
        llmod.add_raw_global(format!("@{} = global i8 1", attach_flag(&m.prefix)));
    }
    for m in modules {
        for (g, w) in &m.globals {
            let (ty, init) = super::realm_image::global_word(triple, &image_slot(w));
            llmod.add_raw_global(format!("@{g} = global {ty} {init}, align 8"));
        }
    }
    for c in cells {
        let slots: Vec<(u32, Slot)> = c.slots.iter().map(|(o, w)| (*o, image_slot(w))).collect();
        let owner = attach_flag(&c.module);
        captured::emit_captured_cell(
            &mut llmod,
            &cell_symbol(c.index),
            &captured::CapturedCell {
                exported: false,
                obj_type: c.obj_type,
                reserved: c.reserved,
                bytes: &c.bytes,
                slots: &slots,
                owner: Some(&owner),
            },
        );
    }
    llmod.to_ir()
}

/// The image unit as an object.
pub fn image_object(
    cells: &[ImageCell],
    modules: &[ImagedModule],
    target: Option<&str>,
) -> Result<Vec<u8>> {
    let resolved = target.and_then(crate::resolve_target_triple);
    let triple = resolved
        .clone()
        .unwrap_or_else(|| "x86_64-unknown-linux-gnu".to_owned());
    crate::linker::compile_ll_to_object(&image_ll(cells, modules, &triple), resolved.as_deref())
}

fn bytes_ll(b: &[u8]) -> String {
    let mut s = String::new();
    for &c in b {
        if c.is_ascii_graphic() && c != b'"' && c != b'\\' || c == b' ' {
            s.push(c as char);
        } else {
            s.push_str(&format!("\\{c:02X}"));
        }
    }
    s
}

/// The runner's roots in root order: (prefix, module global) of every
/// candidate, in init order.
pub fn runner_roots(units: &[Unit], order: &[String]) -> Vec<(String, String)> {
    let by: HashMap<&str, &Unit> = units.iter().map(|u| (u.prefix.as_str(), u)).collect();
    let mut roots: Vec<(String, String)> = Vec::new();
    for p in order {
        if let Some(u) = by.get(p.as_str()) {
            roots.extend(u.module_globals().into_iter().map(|g| (p.clone(), g)));
        }
    }
    roots
}

/// The runner unit: `perry_cteval_runner` hands every candidate module global
/// and its module's attach flag to `js_cteval_begin(roots, flags, n)`, runs
/// each candidate's init in order (verify mode: each attached one), then `js_cteval_cut(roots, n, names, len)`;
/// `names` holds one `<prefix>\t<global>\n` line per root.
pub fn runner_ll(units: &[Unit], order: &[String]) -> String {
    let roots = runner_roots(units, order);
    let mut ll =
        String::from("; Perry CTEVAL runner, generated by perry-codegen::codegen::cteval\n\n");
    ll.push_str("declare i1 @js_cteval_begin(ptr, ptr, i64)\n");
    ll.push_str("declare void @js_cteval_cut(ptr, i64, ptr, i64)\n");
    ll.push_str("declare void @js_cteval_declare(ptr, i64)\n");
    ll.push_str("declare void @js_cteval_run(ptr, ptr, i64)\n");
    // The function infos of the builtins declared pure: the gate admits a
    // builtin closure by its info.
    let infos: Vec<String> = pure_builtin_infos()
        .iter()
        .map(|i| super::realm_image::llvm_identifier(i))
        .collect();
    for i in &infos {
        ll.push_str(&format!("@{i} = external global i8\n"));
    }
    ll.push_str(&format!(
        "@perry_cteval_pure = private constant [{} x ptr] [{}]\n",
        infos.len(),
        infos
            .iter()
            .map(|i| format!("ptr @{i}"))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    for (k, p) in order.iter().enumerate() {
        ll.push_str(&format!(
            "@perry_cteval_mod_{k} = private constant [{} x i8] c\"{}\"\n",
            p.len(),
            bytes_ll(p.as_bytes())
        ));
    }
    for p in order {
        ll.push_str(&format!("declare void @{p}__init()\n"));
        ll.push_str(&format!("@{} = external global i8\n", attach_flag(p)));
    }
    for (_, g) in &roots {
        ll.push_str(&format!("@{g} = external global double\n"));
    }
    let list: Vec<String> = roots.iter().map(|(_, g)| format!("ptr @{g}")).collect();
    ll.push_str(&format!(
        "@perry_cteval_roots = private constant [{} x ptr] [{}]\n",
        roots.len(),
        list.join(", ")
    ));
    let flags: Vec<String> = roots
        .iter()
        .map(|(p, _)| format!("ptr @{}", attach_flag(p)))
        .collect();
    ll.push_str(&format!(
        "@perry_cteval_flags = private constant [{} x ptr] [{}]\n",
        roots.len(),
        flags.join(", ")
    ));
    let names: String = roots.iter().map(|(p, g)| format!("{p}\t{g}\n")).collect();
    ll.push_str(&format!(
        "@perry_cteval_names = private constant [{} x i8] c\"{}\"\n\n",
        names.len(),
        bytes_ll(names.as_bytes())
    ));
    ll.push_str(&format!("define void @{RUNNER}() #0 {{\nentry:\n"));
    // Each module's flag as the link set it, read before the begin clears
    // them: verify mode runs the attached inits only (a module that is not
    // attached keeps its own init, at its own time), the capture runs all.
    for (k, p) in order.iter().enumerate() {
        ll.push_str(&format!("  %f{k} = load i8, ptr @{}\n", attach_flag(p)));
    }
    ll.push_str(&format!(
        "  %all = call i1 @js_cteval_begin(ptr @perry_cteval_roots, ptr @perry_cteval_flags, i64 {})\n",
        roots.len()
    ));
    // The builtins declared pure, for the dispatch gate (capture only).
    ll.push_str(&format!(
        "  call void @js_cteval_declare(ptr @perry_cteval_pure, i64 {})\n",
        infos.len()
    ));
    // Each init under the runtime's trap: a trip or a throw marks that
    // module only, and the next init runs.
    for (k, p) in order.iter().enumerate() {
        ll.push_str(&format!(
            "  %a{k} = icmp ne i8 %f{k}, 0\n  %r{k} = or i1 %all, %a{k}\n  br i1 %r{k}, label %run{k}, label %next{k}\nrun{k}:\n  call void @js_cteval_run(ptr @{p}__init, ptr @perry_cteval_mod_{k}, i64 {})\n  br label %next{k}\nnext{k}:\n",
            p.len()
        ));
    }
    ll.push_str(&format!(
        "  call void @js_cteval_cut(ptr @perry_cteval_roots, i64 {}, ptr @perry_cteval_names, i64 {})\n  ret void\n}}\n\n",
        roots.len(),
        names.len()
    ));
    ll.push_str("attributes #0 = { noinline \"frame-pointer\"=\"all\" }\n");
    ll
}

/// The runner unit as an object.
pub fn runner_object(units: &[Unit], order: &[String], target: Option<&str>) -> Result<Vec<u8>> {
    let triple = target.and_then(crate::resolve_target_triple);
    crate::linker::compile_ll_to_object(&runner_ll(units, order), triple.as_deref())
}

#[cfg(test)]
#[path = "cteval_tests.rs"]
mod tests;
