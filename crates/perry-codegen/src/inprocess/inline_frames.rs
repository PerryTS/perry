//! R-INLINE-FRAMES: an inlined call that can record frames names its inline
//! chain, so `err.stack` lists the frames inlining removed.
//!
//! A body that can reach the collector can also build an `Error`, whose
//! `.stack` is a frame-pointer walk named by function address
//! (`perry-runtime/src/error_stack_frames.rs`). Inlining such a body removes
//! its physical frame. A call that can record frames is one that is not
//! gc-leaf (`gc_call_effects::frame_silent_functions` is the leaf closure).
//! This pass gives each such call inside an inlined body its chain of inlined
//! functions, carried by the call's own location ([`carry`]); at emission
//! (`inline_frames.cpp`) each chain becomes records of a read-only section
//! keyed by the call's return address, and `.stack` rendering
//! (`perry-runtime/src/error_inline_frames.rs`) expands a return address
//! that has records into those frames before the physical one. No
//! statepoint, no stack map.
//!
//! One frame per JS call. A chain lists **bodies** only: the functions that
//! lower a JS body and so own a frame (`LlFunction::js_frame`, the
//! `"perry-js-frame"` attribute). Everything else codegen defines for a JS
//! function (its boxed entry, a guarded trampoline, a forwarder) runs on
//! behalf of the call that reaches the body and has no frame of its own:
//! - inlined into a caller, it adds nothing to the chain (the body it enters
//!   is a frame already, physical or the next chain element);
//! - as the physical function, with its body inlined into it, its own record
//!   names that body's function, so the physical frame is the body's and the
//!   chain does not list the body again.
//!
//! A function with no frame and no stack maps (the guard entry of an indexed
//! clone, its boxed-ABI adapter) is inlined first, alone
//! ([`inline_forwarders`]): every inline site of a body is then judged in the
//! function its copy lands in.
//!
//! Four steps, all in this process (the external `opt` path never inlines
//! a body that can record frames: admission requires `supported`):
//! - [`prepare`], before `always-inline`: a line-0 subprogram on every
//!   inlinable body and every function that calls one, a line-0 location on
//!   every instruction of them that has none (the inliner then gives each
//!   cloned instruction an `inlinedAt` chain), `nomerge` on every call in an
//!   inlinable body that can record frames, and call-site `noinline` where a
//!   chain could not be recorded (a caller without stack maps, a function
//!   past [`MAX_INLINE_CHAINS`] chains, or a body with no function the link
//!   keeps to name its frame, [`frame_function`]): such a body is refused,
//!   never inlined without its frames.
//! - [`stamp`], after the inlining: the chain of each inlined call that can
//!   record frames. An inlined call is either gc-leaf (or an intrinsic /
//!   inline asm), or it gets a chain; anything else fails the compile.
//!   A call of a statement the HIR inliner copied names the statement's
//!   function itself (`COPIED_FRAME_ATTR`), and that function is the
//!   innermost element of its chain, whether LLVM inlined the call or not.
//! - [`keep_physical_frames`], directly after it: the bodies that are still
//!   called keep their own frame. LLVM's inliner runs later in the pipeline
//!   and knows nothing of chains, so a body it copied would lose its frame.
//! - [`emit`]: the unit's object with the section, where the target has one
//!   ([`section_applies`]).
//! - [`finish`], after emission (directly after [`stamp`] when no chain was
//!   stamped): the scopes [`prepare`] created go again. They are scopes
//!   only: the unit emits no debug info for them.

use anyhow::{Result, anyhow};
use inkwell::module::Module;
use inkwell::values::AsValueRef;
use llvm_sys::LLVMAttributeFunctionIndex;
use llvm_sys::core::*;
use llvm_sys::debuginfo::*;
use llvm_sys::prelude::*;
use std::collections::{HashMap, HashSet};

/// Scope (subprogram or lexical block) -> its function's name. By name: the
/// function may be deleted before [`stamp`] asks (its metadata lives as long
/// as the context).
pub(super) type Scopes = HashMap<usize, String>;

/// The lead of a chain line of [`stamp`]: the chain's index from 1, a tab,
/// its functions innermost first, separated by commas.
pub(crate) const INLINE_CHAIN_LINE: &str = "#perry_inline_chain\t";
/// Chains one module may name ([`prepare`] refuses the inlining past it).
/// A chain's carrier is the discriminator of a `DILexicalBlockFile`
/// ([`carry`]): 32 bits, 0 for "no chain". The section's records hold no
/// chain number (each is a return address and a frame's function), so the
/// record format sets no limit of its own.
pub(crate) const MAX_INLINE_CHAINS: u32 = u32::MAX;

/// The number of the chain at `index` of the module's table (from 0): its
/// carrier's discriminator. A table past [`MAX_INLINE_CHAINS`] fails the
/// compile: a truncated number would name another chain's frames.
fn chain_number(index: usize) -> Result<u32> {
    u32::try_from(index)
        .ok()
        .and_then(|index| index.checked_add(1))
        .ok_or_else(|| {
            anyhow!(
                "R-INLINE-FRAMES: this module needs more than {MAX_INLINE_CHAINS} inline \
                 chains (the inliner should have been refused)"
            )
        })
}

/// `PERRY_INLINE_FRAMES_STDPIPE` (`optimize_emit`): a unit with chains is
/// emitted without the section, as a unit without chains is.
pub(super) const STDPIPE: &str = "PERRY_INLINE_FRAMES_STDPIPE";
/// The module's list of the lexical blocks [`carry`] created: a location is
/// a chain's only inside one of them (`inline_frames.cpp`).
const CARRIERS: &std::ffi::CStr = c"perry.inline.chains";

/// What [`prepare`] did, for [`stamp`] and [`finish`].
pub(super) struct Prepared {
    scopes: Scopes,
    /// The functions that own a JS frame ([`owns_frame`]), by name: an
    /// inlined body may be deleted before [`stamp`] asks.
    frames: HashSet<String>,
    /// The module had no debug info before [`prepare`].
    strip: bool,
}

fn name_of(value: LLVMValueRef) -> String {
    let mut len = 0;
    let ptr = unsafe { LLVMGetValueName2(value, &mut len) };
    if ptr.is_null() {
        return String::new();
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len) };
    String::from_utf8_lossy(bytes).into_owned()
}

fn functions(module: &Module<'_>) -> Vec<LLVMValueRef> {
    let mut out = Vec::new();
    unsafe {
        let mut f = LLVMGetFirstFunction(module.as_mut_ptr());
        while !f.is_null() {
            out.push(f);
            f = LLVMGetNextFunction(f);
        }
    }
    out
}

fn is_definition(f: LLVMValueRef) -> bool {
    unsafe { LLVMIsDeclaration(f) == 0 }
}

fn instructions(f: LLVMValueRef) -> Vec<LLVMValueRef> {
    let mut out = Vec::new();
    unsafe {
        let mut block = LLVMGetFirstBasicBlock(f);
        while !block.is_null() {
            let mut inst = LLVMGetFirstInstruction(block);
            while !inst.is_null() {
                out.push(inst);
                inst = LLVMGetNextInstruction(inst);
            }
            block = LLVMGetNextBasicBlock(block);
        }
    }
    out
}

fn is_call(inst: LLVMValueRef) -> bool {
    unsafe { !LLVMIsACallInst(inst).is_null() || !LLVMIsAInvokeInst(inst).is_null() }
}

fn enum_kind(name: &str) -> u32 {
    unsafe { LLVMGetEnumAttributeKindForName(name.as_ptr().cast(), name.len()) }
}

fn has_fn_enum_attr(f: LLVMValueRef, kind: u32) -> bool {
    unsafe { !LLVMGetEnumAttributeAtIndex(f, LLVMAttributeFunctionIndex, kind).is_null() }
}

const GC_LEAF: &str = "gc-leaf-function";
const STACK_OVERFLOW: &str = "js_stack_overflow";
/// A body only inline-frame chains admit (`LlFunction::inline_pays`).
const INLINE_PAYS: &str = "perry-inline-pays";

fn has_string_attr(inst: LLVMValueRef, callee: Option<LLVMValueRef>, key: &str) -> bool {
    unsafe {
        if !LLVMGetCallSiteStringAttribute(
            inst,
            LLVMAttributeFunctionIndex,
            key.as_ptr().cast(),
            key.len() as u32,
        )
        .is_null()
        {
            return true;
        }
        callee.is_some_and(|f| {
            !LLVMGetStringAttributeAtIndex(
                f,
                LLVMAttributeFunctionIndex,
                key.as_ptr().cast(),
                key.len() as u32,
            )
            .is_null()
        })
    }
}

/// The function whose copied statement makes the call `inst`
/// (`RegCounter::copied_frame`).
fn copied_frame(inst: LLVMValueRef) -> Option<String> {
    let key = crate::function::COPIED_FRAME_ATTR;
    unsafe {
        let attr = LLVMGetCallSiteStringAttribute(
            inst,
            LLVMAttributeFunctionIndex,
            key.as_ptr().cast(),
            key.len() as u32,
        );
        if attr.is_null() {
            return None;
        }
        let mut len = 0u32;
        let value = LLVMGetStringAttributeValue(attr, &mut len);
        let bytes = std::slice::from_raw_parts(value.cast::<u8>(), len as usize);
        Some(String::from_utf8_lossy(bytes).into_owned())
    }
}

fn called_function(inst: LLVMValueRef) -> Option<LLVMValueRef> {
    unsafe {
        let callee = LLVMGetCalledValue(inst);
        (!callee.is_null() && !LLVMIsAFunction(callee).is_null()).then_some(callee)
    }
}

/// A call `rewrite-statepoints-for-gc` turns into a statepoint: not an
/// intrinsic, not inline asm, not gc-leaf. Exactly the calls that can reach
/// the collector, and so the ones that can record frames.
fn may_record(inst: LLVMValueRef) -> bool {
    if !is_call(inst) {
        return false;
    }
    unsafe {
        let called = LLVMGetCalledValue(inst);
        if called.is_null() || !LLVMIsAInlineAsm(called).is_null() {
            return false;
        }
    }
    let callee = called_function(inst);
    if callee.is_some_and(|f| unsafe { LLVMGetIntrinsicID(f) } != 0) {
        return false;
    }
    !has_string_attr(inst, callee, GC_LEAF)
}

/// Whether `f` lowers a JS body, and so owns the frame of each call of it.
fn owns_frame(f: LLVMValueRef) -> bool {
    let key = crate::function::JS_FRAME_ATTR;
    unsafe {
        !LLVMGetStringAttributeAtIndex(
            f,
            LLVMAttributeFunctionIndex,
            key.as_ptr().cast(),
            key.len() as u32,
        )
        .is_null()
    }
}

/// Whether `f` can carry an inlined body that records frames: the front end
/// marked it (a function with value homes).
fn carries_chain(f: LLVMValueRef) -> bool {
    let key = "perry-inline-carrier";
    unsafe {
        !LLVMGetStringAttributeAtIndex(
            f,
            LLVMAttributeFunctionIndex,
            key.as_ptr().cast(),
            key.len() as u32,
        )
        .is_null()
    }
}

/// Before [`prepare`]: inline the forwarders, and only them.
///
/// A forwarder is an inlinable function that owns no frame and has no stack
/// maps: it routes a call to a body (a guard entry, a boxed-ABI adapter).
/// [`prepare`] refuses a recording body at a caller without stack maps, and
/// the refusal is a call-site attribute the inliner copies with the call.
/// Judged inside the forwarder, the body stayed a call in every function the
/// forwarder was inlined into, stack maps or not (AWFY Richards:
/// `findTask$idx_u31_N$i32` out of line below `queuePacket$sig`). With the
/// forwarders gone from their callers first, each site of a body is judged
/// in the function its copy lands in. A forwarder's own physical function
/// keeps the call, as before: it has no record to carry a chain.
///
/// `inline` runs `always-inline`; the bodies with a frame or with stack maps
/// are not inlinable while it runs.
///
/// Returns the scopes of the module's own debug info ([`own_scopes`]), read
/// before that first inlining: it deletes a local forwarder whose every call
/// it inlined, and a body that follows the forwarder into a caller has the
/// deleted function's scope in its `inlinedAt` chain.
pub(super) fn inline_forwarders(
    module: &Module<'_>,
    inline: &dyn Fn() -> Result<()>,
) -> Result<Scopes> {
    let scopes = own_scopes(module);
    let always = enum_kind("alwaysinline");
    let inlinable: Vec<LLVMValueRef> = functions(module)
        .into_iter()
        .filter(|&f| is_definition(f) && has_fn_enum_attr(f, always))
        .collect();
    let (forwarders, bodies): (Vec<LLVMValueRef>, Vec<LLVMValueRef>) = inlinable
        .iter()
        .partition(|&&f| !owns_frame(f) && !carries_chain(f));
    let held: HashSet<usize> = bodies.iter().map(|&f| f as usize).collect();
    // Only a forwarder that calls a body changes where a site is judged.
    let routes = forwarders.iter().any(|&f| {
        instructions(f)
            .into_iter()
            .filter(|&i| is_call(i))
            .filter_map(called_function)
            .any(|c| held.contains(&(c as usize)))
    });
    if !routes {
        return Ok(scopes);
    }
    for &f in &bodies {
        unsafe { LLVMRemoveEnumAttributeAtIndex(f, LLVMAttributeFunctionIndex, always) };
    }
    let ran = inline();
    let ctx = unsafe { LLVMGetModuleContext(module.as_mut_ptr()) };
    let attr = unsafe { LLVMCreateEnumAttribute(ctx, always, 0) };
    for &f in &bodies {
        unsafe { LLVMAddAttributeAtIndex(f, LLVMAttributeFunctionIndex, attr) };
    }
    ran.map(|()| scopes)
}

/// The scopes of a module that already has debug info: each definition's
/// subprogram, and the lexical blocks its own instructions name. Empty for a
/// module without debug info ([`prepare`] makes those scopes itself).
fn own_scopes(module: &Module<'_>) -> Scopes {
    let mut scopes = Scopes::new();
    for f in functions(module) {
        let sp = unsafe { LLVMGetSubprogram(f) };
        if !is_definition(f) || sp.is_null() {
            continue;
        }
        let name = name_of(f);
        scopes.insert(sp as usize, name.clone());
        for inst in instructions(f) {
            unsafe {
                let loc = LLVMInstructionGetDebugLoc(inst);
                if !loc.is_null() && LLVMDILocationGetInlinedAt(loc).is_null() {
                    scopes
                        .entry(LLVMDILocationGetScope(loc) as usize)
                        .or_insert_with(|| name.clone());
                }
            }
        }
    }
    scopes
}

/// Before `always-inline`, with the scopes [`inline_forwarders`] read. `None`
/// when no body can be inlined at all.
///
/// `emits`: this process can write the section ([`HOST_EMITS`]).
pub(super) fn prepare(module: &Module<'_>, mut scopes: Scopes, emits: bool) -> Option<Prepared> {
    let always = enum_kind("alwaysinline");
    let all = functions(module);
    let inlinable: HashSet<usize> = all
        .iter()
        .copied()
        .filter(|&f| is_definition(f) && has_fn_enum_attr(f, always))
        .map(|f| f as usize)
        .collect();
    // The calls of statements the HIR inliner copied, per function.
    let mut copied: HashMap<usize, Vec<LLVMValueRef>> = HashMap::new();
    for &f in all.iter().filter(|&&f| is_definition(f)) {
        let calls: Vec<_> = instructions(f)
            .into_iter()
            .filter(|&i| may_record(i) && copied_frame(i).is_some())
            .collect();
        if !calls.is_empty() {
            copied.insert(f as usize, calls);
        }
    }
    if inlinable.is_empty() && copied.is_empty() {
        return None;
    }
    let frames: HashSet<String> = all
        .iter()
        .copied()
        .filter(|&f| is_definition(f) && owns_frame(f))
        .map(name_of)
        .collect();
    let ctx = unsafe { LLVMGetModuleContext(module.as_mut_ptr()) };
    let noinline = unsafe { LLVMCreateEnumAttribute(ctx, enum_kind("noinline"), 0) };
    let nomerge = unsafe { LLVMCreateEnumAttribute(ctx, enum_kind("nomerge"), 0) };

    for &inst in copied.values().flatten() {
        unsafe { LLVMAddCallSiteAttribute(inst, LLVMAttributeFunctionIndex, nomerge) };
        // A module split into units may have the statement's function in
        // another one. Only the attribute names it here, so nothing declared it.
        let symbol = copied_frame(inst).expect("collected by it");
        if module.get_function(&symbol).is_none() {
            let ty = module.get_context().void_type().fn_type(&[], false);
            module.add_function(&symbol, ty, None);
        }
    }

    // Bodies with a call that can record frames, and `nomerge` on those calls:
    // two such calls inlined into one caller must keep their own records.
    let mut recording: HashSet<usize> = HashSet::new();
    // R-INLINE-PAYS judges only bodies an inlined copy must name a chain
    // for: a recording call other than the stack-depth overflow (frame
    // silence ignores that one, and its callers may inline the body anyway).
    let mut chained: HashSet<usize> = HashSet::new();
    for &f in &all {
        if !inlinable.contains(&(f as usize)) {
            continue;
        }
        for inst in instructions(f) {
            if may_record(inst) {
                recording.insert(f as usize);
                if !called_function(inst).is_some_and(|c| name_of(c) == STACK_OVERFLOW) {
                    chained.insert(f as usize);
                }
                unsafe { LLVMAddCallSiteAttribute(inst, LLVMAttributeFunctionIndex, nomerge) };
            }
        }
    }

    // Inline sites, per caller: (call, callee).
    let mut sites: Vec<(LLVMValueRef, Vec<(LLVMValueRef, LLVMValueRef)>)> = Vec::new();
    for &f in &all {
        if !is_definition(f) {
            continue;
        }
        let calls: Vec<_> = instructions(f)
            .into_iter()
            .filter(|&i| is_call(i))
            .filter_map(|i| called_function(i).map(|c| (i, c)))
            .filter(|(_, c)| inlinable.contains(&(*c as usize)) && *c != f)
            .collect();
        if !calls.is_empty() {
            sites.push((f, calls));
        }
    }

    // Upper bound of the chains a function's inlining can create: one per
    // inline path. Memoized; a cycle counts nothing more (always-inline does
    // not inline a recursive call).
    fn bound(
        f: usize,
        sites: &HashMap<usize, Vec<usize>>,
        copied: &HashMap<usize, Vec<LLVMValueRef>>,
        memo: &mut HashMap<usize, u64>,
        open: &mut HashSet<usize>,
    ) -> u64 {
        if let Some(&b) = memo.get(&f) {
            return b;
        }
        if !open.insert(f) {
            return 0;
        }
        // At most one more chain for each call of a copied statement.
        let mut total = copied.get(&f).map_or(0, |calls| calls.len() as u64);
        for &callee in sites.get(&f).map(Vec::as_slice).unwrap_or(&[]) {
            total = total.saturating_add(1 + bound(callee, sites, copied, memo, open));
        }
        open.remove(&f);
        memo.insert(f, total);
        total
    }
    let callee_map: HashMap<usize, Vec<usize>> = sites
        .iter()
        .map(|(f, calls)| {
            (
                *f as usize,
                calls.iter().map(|(_, c)| *c as usize).collect(),
            )
        })
        .collect();
    let mut memo = HashMap::new();
    let mut refused = 0usize;
    let mut scoped: HashSet<usize> = inlinable.clone();
    // One budget for the module: chain indices are module-wide (`stamp`).
    let mut budget = u64::from(MAX_INLINE_CHAINS)
        .saturating_sub(copied.values().map(|calls| calls.len() as u64).sum());
    // R-INLINE-PAYS (`inline_pays`): a body only chains admit, with a call
    // that needs a chain, is inlined only where the copy pays.
    let limits = super::inline_pays::Limits::from_env();
    let pays_diag = std::env::var_os("PERRY_INLINE_PAYS_DIAG").is_some();
    // A copy is judged only when it holds a JS body: the callee owns a frame,
    // or a body is inlined into it (an entry with its body). A function that
    // forwards to a body kept out of line holds none: its copy names no chain
    // element, and refusing it would leave a physical function with no frame
    // of its own between the caller and the body (two frames for one call).
    fn holds_body(
        f: usize,
        frames: &HashSet<String>,
        sites: &HashMap<usize, Vec<usize>>,
        open: &mut HashSet<usize>,
    ) -> bool {
        if frames.contains(&name_of(f as LLVMValueRef)) {
            return true;
        }
        if !open.insert(f) {
            return false;
        }
        let held = sites
            .get(&f)
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .any(|&c| holds_body(c, frames, sites, open));
        open.remove(&f);
        held
    }
    let judged = |caller: LLVMValueRef, call: LLVMValueRef, callee: LLVMValueRef| {
        !limits.all
            && chained.contains(&(callee as usize))
            && has_string_attr(call, Some(callee), INLINE_PAYS)
            && carries_chain(caller)
            && holds_body(callee as usize, &frames, &callee_map, &mut HashSet::new())
    };
    let (admitted, verdicts) = {
        let mut judged_sites = Vec::new();
        for &(caller, ref calls) in &sites {
            let recursive = instructions(caller)
                .into_iter()
                .any(|i| is_call(i) && called_function(i) == Some(caller));
            for &(call, callee) in calls {
                if judged(caller, call, callee) {
                    judged_sites.push(super::inline_pays::Site {
                        caller,
                        call,
                        callee,
                        recursive,
                    });
                }
            }
        }
        let definitions: Vec<LLVMValueRef> =
            all.iter().copied().filter(|&f| is_definition(f)).collect();
        super::inline_pays::admit(
            ctx,
            &definitions,
            &judged_sites,
            &callee_map,
            &limits,
            pays_diag,
        )
    };
    // Where no section can be written for the target ([`section_applies`]),
    // a recording body stays out of line: its physical frame names it. So
    // does every body of a Windows target, from any host: the COFF section
    // is written, but no linked program has read it yet. A module without a
    // triple is emitted for the host.
    let triple = module.get_triple();
    let triple = triple.as_str().to_string_lossy();
    let chains = emits
        && (triple.is_empty()
            || (section_target(&triple)
                && crate::codegen::target_os_of(&triple) != Some("windows")));
    let mut not_paying = 0usize;
    for (f, calls) in &sites {
        let stack_maps = chains && carries_chain(*f);
        for &(call, callee) in calls {
            let records = recording.contains(&(callee as usize));
            if judged(*f, call, callee) {
                let pays = admitted.contains(&(call as usize));
                if pays_diag {
                    eprintln!(
                        "[perry] inline site: {} <- {} {} pays={}",
                        name_of(*f),
                        name_of(callee),
                        verdicts
                            .get(&(call as usize))
                            .map(String::as_str)
                            .unwrap_or(""),
                        pays
                    );
                }
                if !pays {
                    unsafe { LLVMAddCallSiteAttribute(call, LLVMAttributeFunctionIndex, noinline) };
                    not_paying += 1;
                    continue;
                }
            } else if pays_diag {
                eprintln!(
                    "[perry] inline site: {} <- {} records={} stack_maps={}",
                    name_of(*f),
                    name_of(callee),
                    records,
                    stack_maps
                );
            }
            let cost = 1 + bound(
                callee as usize,
                &callee_map,
                &copied,
                &mut memo,
                &mut HashSet::new(),
            );
            // Refused: a caller without stack maps has no record to carry the
            // chain, a function past the chain limit cannot name more, and a
            // body with no function the link keeps has no frame to name (a
            // function that owns no frame needs none).
            let callee_name = name_of(callee);
            if records
                && (!stack_maps
                    || cost > budget
                    || (frames.contains(&callee_name)
                        && frame_function(module, &callee_name).is_none()))
            {
                unsafe { LLVMAddCallSiteAttribute(call, LLVMAttributeFunctionIndex, noinline) };
                refused += 1;
                continue;
            }
            budget = budget.saturating_sub(cost);
            scoped.insert(*f as usize);
        }
    }
    if not_paying > 0 && std::env::var_os("PERRY_INLINE_FRAMES_STATS").is_some() {
        eprintln!("[perry] inline frames: {not_paying} inline sites do not pay (R-INLINE-PAYS)");
    }
    if refused > 0 && std::env::var_os("PERRY_INLINE_FRAMES_STATS").is_some() {
        eprintln!(
            "[perry] inline frames: {refused} inline sites refused (no stack maps, chain limit \
             or no kept frame function)"
        );
    }

    // A function that calls a copied statement carries the chain of that
    // call in the call's location (`carry`), so it needs a scope too.
    scoped.extend(copied.keys().copied());

    // Scopes. A module with debug symbols keeps its own, which `scopes`
    // already holds (`own_scopes`).
    let had_debug = unsafe {
        let name = "llvm.dbg.cu";
        !LLVMGetNamedMetadata(module.as_mut_ptr(), name.as_ptr().cast(), name.len()).is_null()
    };
    unsafe {
        let builder = LLVMCreateDIBuilderDisallowUnresolved(module.as_mut_ptr());
        let mut file: LLVMMetadataRef = std::ptr::null_mut();
        let mut kind_type: LLVMMetadataRef = std::ptr::null_mut();
        let mut created = false;
        for &f in &all {
            if !is_definition(f) {
                continue;
            }
            let name = name_of(f);
            let mut sp = LLVMGetSubprogram(f);
            if sp.is_null() && scoped.contains(&(f as usize)) {
                if file.is_null() {
                    let fname = "<perry>";
                    file = LLVMDIBuilderCreateFile(
                        builder,
                        fname.as_ptr().cast(),
                        fname.len(),
                        "".as_ptr().cast(),
                        0,
                    );
                    let producer = "perry";
                    LLVMDIBuilderCreateCompileUnit(
                        builder,
                        LLVMDWARFSourceLanguage::LLVMDWARFSourceLanguageC,
                        file,
                        producer.as_ptr().cast(),
                        producer.len(),
                        1,
                        "".as_ptr().cast(),
                        0,
                        0,
                        "".as_ptr().cast(),
                        0,
                        // Scopes only: the unit emits no debug info, and a
                        // chain's carrier stays through emission.
                        LLVMDWARFEmissionKind::LLVMDWARFEmissionKindNone,
                        0,
                        0,
                        0,
                        "".as_ptr().cast(),
                        0,
                        "".as_ptr().cast(),
                        0,
                    );
                    kind_type = LLVMDIBuilderCreateSubroutineType(
                        builder,
                        file,
                        std::ptr::null_mut(),
                        0,
                        LLVMDIFlagZero,
                    );
                    created = true;
                }
                sp = LLVMDIBuilderCreateFunction(
                    builder,
                    file,
                    name.as_ptr().cast(),
                    name.len(),
                    name.as_ptr().cast(),
                    name.len(),
                    file,
                    0,
                    kind_type,
                    1,
                    1,
                    0,
                    LLVMDIFlagZero,
                    1,
                );
                LLVMSetSubprogram(f, sp);
            }
            if sp.is_null() {
                continue;
            }
            scopes.insert(sp as usize, name.clone());
            let mut line_zero: LLVMMetadataRef = std::ptr::null_mut();
            for inst in instructions(f) {
                let loc = LLVMInstructionGetDebugLoc(inst);
                if !loc.is_null() {
                    continue;
                }
                if line_zero.is_null() {
                    line_zero =
                        LLVMDIBuilderCreateDebugLocation(ctx, 0, 0, sp, std::ptr::null_mut());
                }
                LLVMInstructionSetDebugLoc(inst, line_zero);
            }
        }
        LLVMDIBuilderFinalize(builder);
        LLVMDisposeDIBuilder(builder);
        if created && !had_debug {
            let key = "Debug Info Version";
            if LLVMGetModuleFlag(module.as_mut_ptr(), key.as_ptr().cast(), key.len()).is_null() {
                let three = LLVMValueAsMetadata(LLVMConstInt(LLVMInt32TypeInContext(ctx), 3, 0));
                LLVMAddModuleFlag(
                    module.as_mut_ptr(),
                    llvm_sys::LLVMModuleFlagBehavior::LLVMModuleFlagBehaviorWarning,
                    key.as_ptr().cast(),
                    key.len(),
                    three,
                );
            }
        }
    }
    Some(Prepared {
        scopes,
        frames,
        strip: !had_debug,
    })
}

/// Whether the link is certain to have a definition of `f`: it is declared
/// here (another codegen unit of the program defines it), or defined here
/// with a linkage the optimizer may not discard. A local or discardable
/// definition whose every call was inlined is deleted, and a chain naming it
/// would reference a symbol no object defines.
fn link_keeps(f: LLVMValueRef) -> bool {
    use llvm_sys::LLVMLinkage::*;
    !is_definition(f)
        || !matches!(
            unsafe { LLVMGetLinkage(f) },
            LLVMInternalLinkage
                | LLVMPrivateLinkage
                | LLVMLinkerPrivateLinkage
                | LLVMLinkerPrivateWeakLinkage
                | LLVMLinkOnceAnyLinkage
                | LLVMLinkOnceODRLinkage
                | LLVMLinkOnceODRAutoHideLinkage
                | LLVMAvailableExternallyLinkage
        )
}

/// The function a chain names for inlined body `name`. A generated body
/// `F$<suffix>` runs the same JS function as its public symbol `F` (`$` is
/// the reserved generated-suffix namespace: no identifier encoding contains
/// one, so the text before the first `$` is the public symbol whatever the
/// suffix says), so its frame is `F`'s. The chain references `F`, which the
/// program keeps anyway, rather than the generated body, which inlining may
/// leave dead and a reference would keep in the binary.
///
/// One rule for every name: the first of `F` and `name` that the link keeps
/// ([`link_keeps`]). `None` when it keeps neither: the frame of such a body
/// cannot be named, so the body is not inlined ([`prepare`] refuses the
/// site; [`stamp`] fails the compile if one got through).
fn frame_function(module: &Module<'_>, name: &str) -> Option<String> {
    let public = name.split_once('$').map(|(public, _)| public);
    public
        .into_iter()
        .chain([name])
        .find(|candidate| {
            module
                .get_function(candidate)
                .is_some_and(|f| link_keeps(f.as_value_ref()))
        })
        .map(str::to_string)
}

/// After the inlining: stamp each inlined call that can record frames with
/// its chain. Returns the chain lines [`emit`] reads (empty when nothing was
/// stamped).
///
/// The carrier of a chain is the call's own location ([`carry`]); the section
/// is written at emission (`inline_frames.cpp`). `carried` is whether this
/// target writes the section ([`section_applies`]): where it does not, the
/// calls stay as they are and the chains are only counted.
pub(super) fn stamp(module: &Module<'_>, prepared: &Prepared, carried: bool) -> Result<String> {
    // One table for the module, not per function: the optimizer after this
    // may still inline a body into another function (a callee whose only
    // collecting calls the leaf analysis ignores is called through a gc-leaf
    // call), and the copied call keeps its location. A module-wide index
    // names the same chain wherever the call ends up.
    let mut lines = String::new();
    let mut stamped = 0usize;
    // Stamped calls a `tail` marker and a following `ret` made tail calls:
    // `notail` turns each into a call and a return.
    let mut tails = 0usize;
    let mut blocks: HashMap<usize, LLVMMetadataRef> = HashMap::new();
    // Inlined functions that own no frame, for the stats line.
    let mut frameless: std::collections::BTreeSet<String> = Default::default();
    let mut table: Vec<Vec<String>> = Vec::new();
    let mut index: HashMap<Vec<String>, u32> = HashMap::new();
    for f in functions(module) {
        if !is_definition(f) {
            continue;
        }
        let fname = name_of(f);
        for inst in instructions(f) {
            if !is_call(inst) {
                continue;
            }
            let loc = unsafe { LLVMInstructionGetDebugLoc(inst) };
            let mut at = if loc.is_null() {
                std::ptr::null_mut()
            } else {
                unsafe { LLVMDILocationGetInlinedAt(loc) }
            };
            let copied = copied_frame(inst);
            if (at.is_null() && copied.is_none()) || !may_record(inst) {
                // Not inlined, or frame-silent (gc-leaf, intrinsic, asm).
                continue;
            }
            // The one named exception: the stack-depth check's overflow call.
            // Frame silence ignores it (`frame_silent_functions`), so a body
            // whose only collecting call it is stays a gc-leaf callee, and
            // the optimizer after the rewrite may copy that body, statepoint
            // and all, into a function whose chain table does not have it.
            // Its RangeError lists the physical frames (ECMA-262 leaves the
            // overflow to the implementation; such frames are not compared).
            if called_function(inst).is_some_and(|c| name_of(c) == STACK_OVERFLOW) {
                continue;
            }
            let scope_name = |scope: LLVMMetadataRef| -> Result<String> {
                prepared
                    .scopes
                    .get(&(scope as usize))
                    .cloned()
                    .ok_or_else(|| {
                        anyhow!(
                            "R-INLINE-FRAMES: a call inlined into `{fname}` has a scope no \
                         function owns, so its frames could not be named"
                        )
                    })
            };
            // Innermost first; the last `inlinedAt` is in `f` itself, whose
            // frame is the physical one.
            let mut chain = Vec::new();
            if !at.is_null() {
                chain.push(scope_name(unsafe { LLVMDILocationGetScope(loc) })?);
            }
            while !at.is_null() {
                let next = unsafe { LLVMDILocationGetInlinedAt(at) };
                if next.is_null() {
                    break;
                }
                chain.push(scope_name(unsafe { LLVMDILocationGetScope(at) })?);
                at = next;
            }
            // One frame per JS call: only a body owns one. A function inlined
            // on the way that owns none (a boxed entry, a trampoline, a
            // forwarder) enters a body, and that body is the call's frame.
            frameless.extend(
                chain
                    .iter()
                    .filter(|n| !prepared.frames.contains(*n))
                    .cloned(),
            );
            let mut chain: Vec<String> = chain
                .iter()
                .filter(|n| prepared.frames.contains(*n))
                .map(|n| {
                    frame_function(module, n).ok_or_else(|| {
                        anyhow!(
                            "R-INLINE-FRAMES: `{n}`, inlined into `{fname}`, has no function \
                             the link keeps to name its frame; such a body must not be inlined"
                        )
                    })
                })
                .collect::<Result<_>>()?;
            // The physical function owns no frame and its own record names
            // the outermost inlined body's function: it is that function's
            // entry with the body inlined into it, and its physical frame is
            // the body's. (It cannot be a recursive call: a function that
            // owns no frame holds no JS call of its own.)
            if !prepared.frames.contains(&fname) && chain.last() == Some(&fname) {
                chain.pop();
            }
            // The copied statement's own function is the innermost frame.
            if let Some(symbol) = copied {
                let named = frame_function(module, &symbol).ok_or_else(|| {
                    anyhow!(
                        "R-INLINE-FRAMES: `{symbol}`, copied into `{fname}`, has no function \
                         the link keeps to name its frame"
                    )
                })?;
                chain.insert(0, named);
            }
            if chain.is_empty() {
                // Every frame of this call is physical.
                continue;
            }
            let id = match index.get(&chain) {
                Some(&id) => id,
                None => {
                    let id = chain_number(table.len())?;
                    table.push(chain.clone());
                    index.insert(chain, id);
                    id
                }
            };
            if carried {
                tails += usize::from(unsafe {
                    LLVMIsTailCall(inst) != 0
                        && !LLVMIsAReturnInst(LLVMGetNextInstruction(inst)).is_null()
                });
                carry(module, f, inst, loc, id, &mut blocks).ok_or_else(|| {
                    anyhow!(
                        "R-INLINE-FRAMES: `{fname}` holds an inlined call that can record \
                         frames but has no scope to carry its chain; such a body must not be \
                         inlined here"
                    )
                })?;
            }
            stamped += 1;
        }
    }
    for (i, chain) in table.iter().enumerate() {
        lines.push_str(INLINE_CHAIN_LINE);
        lines.push_str(&format!("{}\t{}\n", i + 1, chain.join(",")));
    }
    if let Some(stats) = std::env::var_os("PERRY_INLINE_FRAMES_STATS") {
        if stamped > 0 {
            eprintln!(
                "[perry] inline frames: {stamped} inlined calls stamped ({tails} in tail \
                 position), {} chains",
                lines.lines().count()
            );
        }
        if !frameless.is_empty() {
            eprintln!(
                "[perry] inline frames: {} inlined functions own no frame{}",
                frameless.len(),
                if stats == "names" {
                    format!(": {}", frameless.into_iter().collect::<Vec<_>>().join(" "))
                } else {
                    String::new()
                }
            );
        }
    }
    Ok(lines)
}

/// After [`stamp`]: every call that can record frames is `noinline`, unless
/// its callee is only declared here. The chains are complete at this point;
/// a body LLVM's own inliner copied afterwards would have neither a physical
/// frame nor a record (a callback that throws, copied into its one caller).
/// An indirect call is marked too: the optimizer may find its callee. The
/// attribute is copied with the call, so it holds inside a body that is
/// still inlined through a gc-leaf call. A gc-leaf call stays inlinable: its
/// callee records no frame.
pub(super) fn keep_physical_frames(module: &Module<'_>) {
    let ctx = unsafe { LLVMGetModuleContext(module.as_mut_ptr()) };
    let noinline = unsafe { LLVMCreateEnumAttribute(ctx, enum_kind("noinline"), 0) };
    for f in functions(module) {
        for inst in instructions(f) {
            if may_record(inst) && called_function(inst).is_none_or(is_definition) {
                unsafe { LLVMAddCallSiteAttribute(inst, LLVMAttributeFunctionIndex, noinline) };
            }
        }
    }
}

/// The carrier of chain `id` (from 1) on the call `inst` of `f`: the call's
/// location, unchanged but for its scope, which becomes a lexical-block-file
/// with discriminator `id` of a lexical block of that scope. The block is
/// perry's own (`blocks`: one per scope, listed in the module's
/// [`CARRIERS`]), and a lexical block is a distinct node, so no location of
/// the unit's own debug info is ever taken for a chain, whatever
/// discriminator it has; file, line and column stay the call's.
/// Machine instructions keep their location through instruction selection
/// also in a unit that emits no debug info, and the emission handler reads
/// the chain of each call it prints.
/// The call is `notail` (its return address is the chain's key) and
/// `nomerge` (two calls are never joined into one, which could keep at most
/// one chain; the handler fails the compile on a call that lost its chain
/// that way).
/// `None` when the call has no scope (its function has no subprogram).
fn carry(
    module: &Module<'_>,
    f: LLVMValueRef,
    inst: LLVMValueRef,
    loc: LLVMMetadataRef,
    id: u32,
    blocks: &mut HashMap<usize, LLVMMetadataRef>,
) -> Option<()> {
    unsafe {
        let (line, column, scope, at) = if loc.is_null() {
            (0, 0, LLVMGetSubprogram(f), std::ptr::null_mut())
        } else {
            (
                LLVMDILocationGetLine(loc),
                LLVMDILocationGetColumn(loc),
                LLVMDILocationGetScope(loc),
                LLVMDILocationGetInlinedAt(loc),
            )
        };
        if scope.is_null() {
            return None;
        }
        let file = LLVMDIScopeGetFile(scope);
        if file.is_null() {
            return None;
        }
        let ctx = LLVMGetModuleContext(module.as_mut_ptr());
        let builder = LLVMCreateDIBuilderDisallowUnresolved(module.as_mut_ptr());
        let block = *blocks.entry(scope as usize).or_insert_with(|| {
            let block = LLVMDIBuilderCreateLexicalBlock(builder, scope, file, 0, 0);
            LLVMAddNamedMetadataOperand(
                module.as_mut_ptr(),
                CARRIERS.as_ptr(),
                LLVMMetadataAsValue(ctx, block),
            );
            block
        });
        let tagged = LLVMDIBuilderCreateLexicalBlockFile(builder, block, file, id);
        LLVMDisposeDIBuilder(builder);
        let carried = LLVMDIBuilderCreateDebugLocation(ctx, line, column, tagged, at);
        LLVMInstructionSetDebugLoc(inst, carried);
        let nomerge = LLVMCreateEnumAttribute(ctx, enum_kind("nomerge"), 0);
        LLVMAddCallSiteAttribute(inst, LLVMAttributeFunctionIndex, nomerge);
        if !LLVMIsACallInst(inst).is_null() {
            LLVMSetTailCallKind(inst, llvm_sys::LLVMTailCallKind::LLVMTailCallKindNoTail);
        }
    }
    Some(())
}

/// Whether [`emit`] writes the section for this target: ELF, Mach-O or
/// COFF, from a host with LLVM's C++ API. Not Android, whose
/// runtime captures no native frames, nor OpenHarmony, where no program has
/// read the section: a recording body stays out of line there.
pub(super) fn section_applies(effective_target: &str) -> bool {
    HOST_EMITS && section_target(effective_target)
}

/// Whether this host links LLVM's C++ API: LLVM-C.dll has no way to add to
/// an emission.
pub(super) const HOST_EMITS: bool = cfg!(not(windows));

/// [`section_applies`] from the target alone.
fn section_target(effective_target: &str) -> bool {
    ["linux", "apple", "windows"]
        .iter()
        .any(|os| effective_target.contains(os))
        && !matches!(
            crate::codegen::target_os_of(effective_target),
            Some("android" | "ohos")
        )
}

/// The object (or assembly text) of `module` with its inline-frame section:
/// `chains` are [`stamp`]'s lines.
#[cfg(not(windows))]
pub(super) fn emit(
    tm: &inkwell::targets::TargetMachine,
    module: &Module<'_>,
    object: bool,
    chains: &str,
) -> Result<Vec<u8>> {
    // Line i = chain i + 1: its functions.
    let mut table = String::new();
    for (i, line) in chains.lines().enumerate() {
        let (id, names) = line
            .strip_prefix(INLINE_CHAIN_LINE)
            .and_then(|rest| rest.split_once('\t'))
            .ok_or_else(|| anyhow!("R-INLINE-FRAMES: not a chain line: {line}"))?;
        if id.parse::<usize>().ok() != Some(i + 1) {
            return Err(anyhow!("R-INLINE-FRAMES: chain {id} at line {}", i + 1));
        }
        table.push_str(names);
        table.push('\n');
    }
    emit_with(tm, module, object, Some(&table))
}

/// [`emit`] with the chain table `inline_frames.cpp` takes; without one the
/// same entry writes no section.
#[cfg(not(windows))]
pub(super) fn emit_with(
    tm: &inkwell::targets::TargetMachine,
    module: &Module<'_>,
    object: bool,
    table: Option<&str>,
) -> Result<Vec<u8>> {
    use std::ffi::{CStr, c_char, c_void};
    unsafe extern "C" {
        fn perry_llvm_emit_with_inline_frames(
            machine: *mut c_void,
            module: LLVMModuleRef,
            object: bool,
            chains: *const c_char,
            chains_len: usize,
            out: *mut LLVMMemoryBufferRef,
            error: *mut *mut c_char,
        ) -> bool;
    }
    let mut buffer: LLVMMemoryBufferRef = std::ptr::null_mut();
    let mut error: *mut c_char = std::ptr::null_mut();
    // SAFETY: `tm` and `module` are live; `table` outlives the call.
    let failed = unsafe {
        perry_llvm_emit_with_inline_frames(
            tm.as_mut_ptr().cast(),
            module.as_mut_ptr(),
            object,
            table.map_or(std::ptr::null(), |t| t.as_ptr().cast()),
            table.map_or(0, str::len),
            &mut buffer,
            &mut error,
        )
    };
    if failed {
        // SAFETY: on failure `error` is a message the callee allocated.
        let reason = unsafe {
            let text = CStr::from_ptr(error).to_string_lossy().into_owned();
            LLVMDisposeMessage(error);
            text
        };
        return Err(anyhow!(
            "emission with the inline-frame section failed: {reason}"
        ));
    }
    // SAFETY: on success `buffer` is a buffer this call owns.
    let bytes = unsafe {
        let start = LLVMGetBufferStart(buffer).cast::<u8>();
        let size = LLVMGetBufferSize(buffer);
        let bytes = std::slice::from_raw_parts(start, size).to_vec();
        LLVMDisposeMemoryBuffer(buffer);
        bytes
    };
    Ok(bytes)
}

#[cfg(windows)]
pub(super) fn emit_with(
    _: &inkwell::targets::TargetMachine,
    _: &Module<'_>,
    _: bool,
    _: Option<&str>,
) -> Result<Vec<u8>> {
    Err(anyhow!(
        "the emission with passes of our own needs LLVM's C++ API"
    ))
}

/// Whether [`emit_with`] can emit for `effective_target`: every native target,
/// on a host that links LLVM's C++ API.
pub(super) fn own_entry_applies(effective_target: &str) -> bool {
    cfg!(not(windows)) && !effective_target.starts_with("wasm")
}

#[cfg(windows)]
pub(super) fn emit(
    _: &inkwell::targets::TargetMachine,
    _: &Module<'_>,
    _: bool,
    _: &str,
) -> Result<Vec<u8>> {
    Err(anyhow!("the inline-frame section needs LLVM's C++ API"))
}

/// After emission (or directly after [`stamp`] when nothing was stamped):
/// drop the debug info [`prepare`] created.
pub(super) fn finish(module: &Module<'_>, prepared: Prepared) {
    #[cfg(not(windows))]
    {
        unsafe extern "C" {
            fn perry_llvm_drop_inline_chain_carriers(module: LLVMModuleRef);
        }
        // SAFETY: `module` is live.
        unsafe { perry_llvm_drop_inline_chain_carriers(module.as_mut_ptr()) };
    }
    if prepared.strip {
        unsafe {
            LLVMStripModuleDebugInfo(module.as_mut_ptr());
        }
    }
}

#[cfg(test)]
#[path = "inline_frames_tests.rs"]
mod tests;
