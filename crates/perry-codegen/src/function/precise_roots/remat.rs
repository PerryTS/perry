//! Rematerialize global-backed roots instead of relocating them.
//!
//! # What this removes
//!
//! A root slot whose only heap value is a copy of a GC-root *global* does not
//! need to be a root. On the Claude Code bundle's largest function
//! (`__25747`, 24% of every RS4GC relocation in the bundle) 1,326 of its 1,721
//! root allocas were exactly that, and they produced 90% of its 3.3 M
//! relocations:
//!
//! - **1,171 named locals holding a string literal** — `var X = "…"` stores
//!   `load double, ptr @<mod>_.str.N.handle` into the local's slot, and the
//!   slot then lives (and is relocated at every statepoint) until the function
//!   returns;
//! - **155 entry-hoisted class-keys caches** — `entry_init_load_rooted_global`
//!   copies `@perry_class_keys_*` into a slot once per function (#7876).
//!
//! Both globals are registered roots the collector marks AND rewrites on
//! evacuation, and neither is ever reassigned after module init. So the value a
//! relocation would have produced is, at every point, simply the global's
//! current value — one load, no spill, no `gc.relocate`, no stack-map entry.
//!
//! # The transform (native RS4GC lowering only)
//!
//! For an eligible slot `S` backed by global `@G`:
//!
//! ```llvm
//! store double %h, ptr %S         ; %h = load double, ptr @G
//! ; becomes
//! store double 0x7FFC000000004D52, ptr %S   ; REMAT_MARK: "holds @G's value"
//!
//! %r = load double, ptr %S
//! ; becomes
//! %r.rmv = load double, ptr %S
//! %r.rmb = bitcast double %r.rmv to i64
//! %r.rmk = icmp eq i64 %r.rmb, <REMAT_MARK>
//! %r.rmg = load double, ptr @G                ; re-read AT THE USE
//! %r = select i1 %r.rmk, double %r.rmg, double %r.rmv
//! ```
//!
//! and the slot stays a plain alloca: no `ptr addrspace(1)` retype, so RS4GC
//! never sees it. After `mem2reg` the slot is a phi of constants (the marker,
//! `undefined`, …); where the `@G` store dominates the use the select folds and
//! the whole read is the single `load @G`. The marker lives in the reserved
//! `0x7FFC` special-constant band, so it is never a heap reference and never a
//! value user code can observe (every read of the slot is rewritten).
//!
//! # Correctness conditions (all checked here, on the emitted IR)
//!
//! A slot is rematerialized only if ALL of these hold; otherwise it stays an
//! ordinary relocated root, byte-for-byte the previous lowering:
//!
//! 1. **The global is a registered root the collector rewrites.** Only two
//!    families qualify, matched by name ([`is_rematerializable_global`]):
//!    string-literal handles (`__perry_init_strings_*` stores each one and
//!    immediately calls `js_gc_register_global_root` on it,
//!    `codegen/string_pool.rs`) and `@perry_class_keys_*` (registered the same
//!    way, #5042). Evacuation and old-page defrag rewrite the global in place,
//!    which is what makes a fresh load equal to the relocated copy.
//! 2. **The global is never reassigned after initialization.** Each is written
//!    exactly once, by its module's init. `@perry_global_*` (module `let`/`var`
//!    bindings) and `@perry_static_*` (static fields) are registered roots too,
//!    but the PROGRAM assigns them, so a re-read could observe a later
//!    assignment; they are deliberately not matched. As a belt-and-braces check
//!    a function that itself stores to `@G` disqualifies `@G`.
//! 3. **The global is initialized before the use.** The string pool and class
//!    keys are built at the top of the module's init (`__perry_init_strings_*`),
//!    before any user code of that module runs, and every stored value was
//!    itself a load of `@G`, so the store already observed the initialized
//!    global. (In an import cycle that runs a function before its module's init
//!    the stored value would be the uninitialized `0`; the re-read would then
//!    see the initialized global, which is the value the program was supposed to
//!    have. It never observes a *different* initialized object.)
//! 4. **Every store into the slot is either a load of that one `@G` (through
//!    bit-preserving `bitcast`s only) or a constant**, and every other mention
//!    of the slot is its `alloca`, its shadow bind, or a whole `load`. A constant
//!    is never a heap reference, so it needs no root either; it is kept as is.
//!    Any other shape — a call result, a phi, a second global, the slot's
//!    address escaping — leaves the slot a root.
//!
//! **Worker programs** (#10399): with a `new Worker` in the program the handle
//! and class-keys globals are `thread_local`, each thread runs its own module
//! init and registers its own copy with its own collector. A function never
//! migrates threads, so the re-read names the same thread's copy the stored
//! value came from; the condition set above holds per thread unchanged.
//!
//! **Shadow-stack lowering** (targets without native roots) is untouched: there
//! the collector rewrites the bound alloca in place and nothing is relocated.
//!
//! # Why reloading beats relocating
//!
//! A relocated root costs, at EVERY statepoint it is live across, one stack-map
//! entry, one `gc.relocate`, and in practice a spill and a reload; for a
//! function-lifetime local that is every call in the function. A rematerialized
//! value costs one load of `@G` per *use*. The statepoint side is also where
//! RS4GC's compile time goes (`__25747`: 142k → 3.66M instructions, 125 s).

use super::super::ir_line::{Body, Name, Op, Span, Ty};

/// The "slot currently holds `@G`'s value" marker. In the reserved `0x7FFC`
/// special-constant band beside `undefined`/`null`/`true`/`false`/hole/TDZ
/// (`nanbox.rs`), and none of those. Never a heap reference, never observable.
pub(crate) const REMAT_MARK: u64 = 0x7FFC_0000_0000_4D52;

/// One slot's rematerialization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Plan {
    /// The backing global (`@m_.str.3.handle`).
    pub global: Name,
    /// The type the global is loaded as (`double` for a string handle, `i64`
    /// for a class-keys array pointer), exactly as the original load read it.
    pub global_ty: Ty,
}

/// The planned slots, by the slot's name.
#[derive(Debug, Default)]
pub(super) struct Plans(Vec<Option<Plan>>);

impl Plans {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn get(&self, slot: Name) -> Option<Plan> {
        self.0.get(slot.index()).copied().flatten()
    }
}

/// Is `name` (no `@`) a string-literal handle global — `<mod>_.str.<N>.handle`,
/// or `.str.<N>.handle` for a pool built without a module prefix?
///
/// Same family `root_reload.rs::is_string_handle_global` reloads (#7664); the
/// prefix-less form is accepted here too because it is the same pool with an
/// empty `module_prefix` (`strings.rs`).
fn is_string_handle_global(name: &str) -> bool {
    let Some(rest) = name.strip_suffix(".handle") else {
        return false;
    };
    let digits = if let Some(d) = rest.strip_prefix(".str.") {
        d
    } else {
        match rest.rsplit_once("_.str.") {
            Some((head, d)) if !head.is_empty() => d,
            _ => return false,
        }
    };
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Is `name` (no `@`) a per-class canonical keys-array global? Excludes the
/// packed rodata the array is built from (`perry_class_keys_packed_*`), which
/// is a constant byte string and never a heap reference.
fn is_class_keys_global(name: &str) -> bool {
    name.starts_with("perry_class_keys_") && !name.starts_with("perry_class_keys_packed_")
}

/// Conditions 1–2's name half: registered, rewritten on evacuation, written
/// only by module init. See the module docs for why nothing else qualifies.
pub(crate) fn is_rematerializable_global(name: &str) -> bool {
    is_string_handle_global(name) || is_class_keys_global(name)
}

/// The bit pattern of a constant store operand, or `None` if `v` is not a
/// constant this pass understands. Only used to prove the constant is not the
/// marker; every constant is non-heap by construction (addresses are runtime).
fn constant_bits(ty: Ty, v: &str) -> Option<u64> {
    match ty {
        Ty::I64 => v
            .parse::<i64>()
            .map(|n| n as u64)
            .ok()
            .or_else(|| v.parse::<u64>().ok()),
        Ty::Double => {
            if let Some(hex) = v.strip_prefix("0x") {
                if hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return u64::from_str_radix(hex, 16).ok();
                }
                return None;
            }
            v.parse::<f64>().ok().map(f64::to_bits)
        }
        _ => None,
    }
}

/// How a register was defined, in the two shapes a global-backed value can
/// take between its load and its store.
#[derive(Clone, Copy)]
enum Def {
    /// `load T, ptr @G`.
    GlobalLoad(Ty, Name),
    /// `bitcast A %x to B` between `i64` and `double`.
    Bitcast(Name),
}

/// Follow bit-preserving casts back to a global load: `Some((T, @G))`.
fn resolve_global(defs: &[Option<Def>], mut reg: Name) -> Option<(Ty, Name)> {
    for _ in 0..8 {
        match defs[reg.index()]? {
            Def::GlobalLoad(ty, g) => return Some((ty, g)),
            Def::Bitcast(src) => reg = src,
        }
    }
    None
}

/// Decide which of `root_ptrs` are backed by one immutable rooted global.
/// Pure analysis; [`apply`] does the rewrite.
pub(super) fn plan(body: &Body, root_ptrs: &[Name]) -> Plans {
    if root_ptrs.is_empty() {
        return Plans::default();
    }
    /// What the walk knows about a name.
    #[derive(Clone, Copy, Default)]
    struct Fact {
        root: bool,
        /// A root used in a way that keeps it a root.
        disqualified: bool,
        /// A global this function stores to.
        stored: bool,
    }
    let mut facts = vec![Fact::default(); body.name_count()];
    for root in root_ptrs {
        facts[root.index()].root = true;
    }
    let mut defs: Vec<Option<Def>> = vec![None; body.name_count()];
    // Every store into a root: `(root, type, value, value when a local)`.
    let mut stores: Vec<(Name, Ty, Span, Option<Name>)> = Vec::new();

    for line in body.lines() {
        // Classify the one root access this line may be. Each recognized shape
        // names its root exactly once, as the pointer operand.
        let mut accessed: Option<Name> = None;
        match line.op {
            Op::Load { ty, ptr } if ty.word().is_some() => {
                accessed = Some(ptr);
                if let (Some(result), Some(_)) = (line.result, body.global(ptr)) {
                    defs[result.index()] = Some(Def::GlobalLoad(ty, ptr));
                }
            }
            Op::WordCast { src, .. } => {
                if let Some(result) = line.result {
                    defs[result.index()] = Some(Def::Bitcast(src));
                }
            }
            Op::Store {
                ty,
                value,
                local,
                ptr,
            } => {
                if body.global(ptr).is_some() {
                    facts[ptr.index()].stored = true;
                } else if facts[ptr.index()].root
                    && ty.word().is_some()
                    && !local.is_some_and(|value| facts[value.index()].root)
                {
                    stores.push((ptr, ty, value, local));
                    accessed = Some(ptr);
                }
            }
            Op::ShadowBind { ptr, .. } => accessed = Some(ptr),
            Op::Alloca(_) => accessed = line.result,
            _ => {}
        }
        // Fail closed: any mention of a root beyond the one recognized access
        // (its address passed to a call, a GEP, a second operand, …).
        for mention in body.mentions(line) {
            let fact = &mut facts[mention.name.index()];
            if !fact.root {
                continue;
            }
            if accessed == Some(mention.name) {
                accessed = None;
                continue;
            }
            fact.disqualified = true;
        }
    }

    let mut backing: Vec<Option<Plan>> = vec![None; body.name_count()];
    for (root, ty, value, local) in stores {
        let fact = &mut facts[root.index()];
        if fact.disqualified {
            continue;
        }
        let kept = match local {
            Some(value) => match resolve_global(&defs, value) {
                Some((global_ty, global))
                    if body.global(global).is_some_and(is_rematerializable_global)
                        && backing[root.index()].is_none_or(|plan| plan.global == global) =>
                {
                    backing[root.index()] = Some(Plan { global, global_ty });
                    true
                }
                _ => false,
            },
            None => constant_bits(ty, body.str(value)).is_some_and(|bits| bits != REMAT_MARK),
        };
        fact.disqualified = !kept;
    }
    let mut any = false;
    for (slot, fact) in backing.iter_mut().zip(&facts) {
        if fact.disqualified || slot.is_some_and(|plan| facts[plan.global.index()].stored) {
            *slot = None;
        }
        any |= slot.is_some();
    }
    if any {
        Plans(backing)
    } else {
        Plans::default()
    }
}

fn mark_literal(ty: Ty) -> String {
    match ty {
        Ty::Double => format!("0x{REMAT_MARK:016X}"),
        _ => (REMAT_MARK as i64).to_string(),
    }
}

/// Rewrite every access to a planned slot (see the module docs). Lines not
/// touching a planned slot stay as they are.
pub(super) fn apply(body: &mut Body, plans: &Plans) {
    let mark_i64 = (REMAT_MARK as i64).to_string();
    body.rewrite(|out, _, line| {
        let body = out.body();
        let text = match (line.op, line.result) {
            (Op::Alloca(ty), Some(reg)) if plans.get(reg).is_some() => {
                // mem2reg needs a dominating definition on read-before-store
                // paths, same reason the root form null-inits its slots.
                let (ty, zero) = if ty == Ty::Double {
                    ("double", "0.0")
                } else {
                    ("i64", "0")
                };
                let text = format!("  store {ty} {zero}, ptr %{}\n", body.name(reg));
                out.keep(line);
                text
            }
            // The value is `@G`'s; record THAT, not the soon-stale address.
            (
                Op::Store {
                    ty,
                    local: Some(_),
                    ptr,
                    ..
                },
                _,
            ) if plans.get(ptr).is_some() => format!(
                "  store {} {}, ptr %{}\n",
                ty.word().expect("a planned slot holds words"),
                mark_literal(ty),
                body.name(ptr)
            ),
            (Op::Load { ty, ptr }, Some(result)) if plans.get(ptr).is_some() => {
                let plan = plans.get(ptr).expect("checked above");
                let word = ty.word().expect("a planned slot holds words");
                let global_word = plan.global_ty.word().expect("a global holds a word");
                let (result, ptr) = (body.name(result), body.name(ptr));
                let global = body.name(plan.global);
                let mut text = format!("  %{result}.rmv = load {word}, ptr %{ptr}\n");
                let bits = if ty == Ty::Double {
                    text.push_str(&format!(
                        "  %{result}.rmb = bitcast double %{result}.rmv to i64\n"
                    ));
                    "rmb"
                } else {
                    "rmv"
                };
                text.push_str(&format!(
                    "  %{result}.rmk = icmp eq i64 %{result}.{bits}, {mark_i64}\n  %{result}.rmg = load {global_word}, ptr {global}\n"
                ));
                let current = if plan.global_ty == ty {
                    "rmg"
                } else {
                    text.push_str(&format!(
                        "  %{result}.rmc = bitcast {global_word} %{result}.rmg to {word}\n"
                    ));
                    "rmc"
                };
                text.push_str(&format!(
                    "  %{result} = select i1 %{result}.rmk, {word} %{result}.{current}, {word} %{result}.rmv\n"
                ));
                text
            }
            _ => return out.keep(line),
        };
        out.push(&text);
    });
}

#[cfg(test)]
mod tests;
