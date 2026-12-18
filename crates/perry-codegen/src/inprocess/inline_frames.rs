//! R-INLINE-FRAMES: an inlined call that can record frames names its inline
//! chain, so `err.stack` lists the frames inlining removed.
//!
//! A body that can reach the collector can also build an `Error`, whose
//! `.stack` is a frame-pointer walk named by function address
//! (`perry-runtime/src/error_stack_frames.rs`). Inlining such a body removes
//! its physical frame. Every call that can record frames is a statepoint
//! (`gc_call_effects::frame_silent_functions` is the leaf closure, so a call
//! that is not gc-leaf is exactly one that can reach the collector) and so has
//! a stack-map record keyed by its return address. This pass gives each such
//! call inside an inlined body a statepoint ID that names its chain of
//! inlined functions; the compact-map rewrite (`gc_map.rs`) turns the IDs into
//! a cold per-function table, and `.stack` rendering expands a return address
//! that has a chain into those frames before the physical one.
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
//! Three steps, all in this process (the external `opt` path never inlines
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
//! - [`stamp`], directly before `rewrite-statepoints-for-gc`: the
//!   `"statepoint-id"` of each inlined call that can record frames. The check
//!   that makes "can record frames" and "can reach the collector" one thing:
//!   an inlined call is either gc-leaf (or an intrinsic / inline asm), or it
//!   gets a chain; anything else fails the compile.
//! - [`finish`], after the rewrite: the debug info [`prepare`] created goes
//!   again (a normal build has none).

use crate::gc_map::{inline_chain_statepoint_id, INLINE_CHAIN_LINE, MAX_INLINE_CHAINS};
use anyhow::{anyhow, Result};
use inkwell::module::Module;
use inkwell::values::AsValueRef;
use llvm_sys::core::*;
use llvm_sys::debuginfo::*;
use llvm_sys::prelude::*;
use llvm_sys::LLVMAttributeFunctionIndex;
use std::collections::{HashMap, HashSet};

/// What [`prepare`] did, for [`stamp`] and [`finish`].
pub(super) struct Prepared {
    /// Scope (subprogram or lexical block) -> its function's name.
    scopes: HashMap<usize, String>,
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

fn has_stack_maps(f: LLVMValueRef) -> bool {
    unsafe {
        let gc = LLVMGetGC(f);
        !gc.is_null() && std::ffi::CStr::from_ptr(gc).to_bytes() == b"statepoint-example"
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
pub(super) fn inline_forwarders(
    module: &Module<'_>,
    inline: &dyn Fn() -> Result<()>,
) -> Result<()> {
    let always = enum_kind("alwaysinline");
    let inlinable: Vec<LLVMValueRef> = functions(module)
        .into_iter()
        .filter(|&f| is_definition(f) && has_fn_enum_attr(f, always))
        .collect();
    let (forwarders, bodies): (Vec<LLVMValueRef>, Vec<LLVMValueRef>) = inlinable
        .iter()
        .partition(|&&f| !owns_frame(f) && !has_stack_maps(f));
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
        return Ok(());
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
    ran
}

/// Before `always-inline`. `None` when no body can be inlined at all.
pub(super) fn prepare(module: &Module<'_>) -> Option<Prepared> {
    let always = enum_kind("alwaysinline");
    let all = functions(module);
    let inlinable: HashSet<usize> = all
        .iter()
        .copied()
        .filter(|&f| is_definition(f) && has_fn_enum_attr(f, always))
        .map(|f| f as usize)
        .collect();
    if inlinable.is_empty() {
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
        memo: &mut HashMap<usize, u64>,
        open: &mut HashSet<usize>,
    ) -> u64 {
        if let Some(&b) = memo.get(&f) {
            return b;
        }
        if !open.insert(f) {
            return 0;
        }
        let mut total = 0u64;
        for &callee in sites.get(&f).map(Vec::as_slice).unwrap_or(&[]) {
            total = total.saturating_add(1 + bound(callee, sites, memo, open));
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
    let mut budget = u64::from(MAX_INLINE_CHAINS);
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
            && has_stack_maps(caller)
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
        super::inline_pays::admit(ctx, &definitions, &judged_sites, &callee_map, &limits, pays_diag)
    };
    let mut not_paying = 0usize;
    for (f, calls) in &sites {
        let stack_maps = has_stack_maps(*f);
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
            let cost = 1 + bound(callee as usize, &callee_map, &mut memo, &mut HashSet::new());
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

    // Scopes. A module with debug symbols keeps its own; the scope map then
    // also learns its lexical blocks from the locations already present.
    let had_debug = unsafe {
        let name = "llvm.dbg.cu";
        !LLVMGetNamedMetadata(module.as_mut_ptr(), name.as_ptr().cast(), name.len()).is_null()
    };
    let mut scopes: HashMap<usize, String> = HashMap::new();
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
                        LLVMDWARFEmissionKind::LLVMDWARFEmissionKindLineTablesOnly,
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
                    if LLVMDILocationGetInlinedAt(loc).is_null() {
                        scopes
                            .entry(LLVMDILocationGetScope(loc) as usize)
                            .or_insert_with(|| name.clone());
                    }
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

/// Directly before `rewrite-statepoints-for-gc`: stamp each inlined call that
/// can record frames with its chain. Returns the chain lines the compact-map
/// rewrite reads (empty when nothing was stamped).
pub(super) fn stamp(module: &Module<'_>, prepared: &Prepared, emit_asm: bool) -> Result<String> {
    // One table for the module, not per function: the optimizer after the
    // rewrite may still inline a body whose calls are statepoints into
    // another function (a callee whose only collecting calls the leaf
    // analysis ignores is called through a gc-leaf call), and the copied
    // statepoint keeps its ID. A module-wide index names the same chain
    // wherever the call ends up; the compact-map rewrite gives each function
    // only the chains its own records name.
    let mut lines = String::new();
    let mut stamped = 0usize;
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
            if loc.is_null() {
                continue;
            }
            let mut at = unsafe { LLVMDILocationGetInlinedAt(loc) };
            if at.is_null() || !may_record(inst) {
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
            let mut chain = vec![scope_name(unsafe { LLVMDILocationGetScope(loc) })?];
            loop {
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
            if chain.is_empty() {
                // Every frame of this call is physical.
                continue;
            }
            if !has_stack_maps(f) || !emit_asm {
                return Err(anyhow!(
                    "R-INLINE-FRAMES: `{fname}` holds an inlined call that can record frames \
                     (in `{}`) but has no stack-map record to name its chain; such a body \
                     must not be inlined here",
                    chain[0]
                ));
            }
            let id = match index.get(&chain) {
                Some(&id) => id,
                None => {
                    table.push(chain.clone());
                    let id = table.len() as u32;
                    if id > MAX_INLINE_CHAINS {
                        return Err(anyhow!(
                            "R-INLINE-FRAMES: this module needs more than {MAX_INLINE_CHAINS} \
                             inline chains (the inliner should have been refused)"
                        ));
                    }
                    index.insert(chain, id);
                    id
                }
            };
            let key = "statepoint-id";
            let value = inline_chain_statepoint_id(id).to_string();
            unsafe {
                let ctx = LLVMGetModuleContext(module.as_mut_ptr());
                let attr = LLVMCreateStringAttribute(
                    ctx,
                    key.as_ptr().cast(),
                    key.len() as u32,
                    value.as_ptr().cast(),
                    value.len() as u32,
                );
                LLVMAddCallSiteAttribute(inst, LLVMAttributeFunctionIndex, attr);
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
                "[perry] inline frames: {stamped} inlined calls stamped, {} chains",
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

/// After the rewrite: drop the debug info [`prepare`] created.
pub(super) fn finish(module: &Module<'_>, prepared: Prepared) {
    if prepared.strip {
        unsafe {
            LLVMStripModuleDebugInfo(module.as_mut_ptr());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use inkwell::context::Context;
    use inkwell::passes::PassBuilderOptions;
    use inkwell::targets::{CodeModel, RelocMode, Target, TargetTriple};
    use inkwell::OptimizationLevel;

    /// `prepare`, `always-inline`, `stamp` over `ir`: the chain lines and the
    /// module's IR afterwards.
    fn chains_of(ir: &str, module_name: &str) -> Result<(String, String)> {
        super::super::global_init(&[]);
        let context = Context::create();
        let module = super::super::parse_ir_text(&context, ir, module_name)?;
        let target_name = "x86_64-unknown-linux-gnu";
        let triple = TargetTriple::create(target_name);
        let target = Target::from_triple(&triple).map_err(|e| anyhow!("{e}"))?;
        let tm = target
            .create_target_machine(
                &triple,
                super::super::default_cpu_for_triple(target_name),
                "",
                OptimizationLevel::None,
                RelocMode::PIC,
                CodeModel::Default,
            )
            .ok_or_else(|| anyhow!("no target machine"))?;
        module.set_triple(&triple);
        let inline = || {
            module
                .run_passes(
                    crate::linker::STATEPOINT_INLINE_PASS,
                    &tm,
                    PassBuilderOptions::create(),
                )
                .map_err(|e| anyhow!("{e}"))
        };
        inline_forwarders(&module, &inline)?;
        let prepared = prepare(&module).expect("an inlinable body");
        inline()?;
        let lines = stamp(&module, &prepared, true)?;
        Ok((lines, module.print_to_string().to_string()))
    }

    /// Every generated body of `F` whose calls are all inlined is deleted;
    /// the chain names `F`, whatever the suffix (LINKFIX1: `$idx_u31_6` and
    /// `$receiver5$pshape` named the deleted body and the link failed).
    #[test]
    fn a_generated_body_of_any_suffix_is_its_public_function_frame() {
        for suffix in [
            "$idx_u31_6",
            "$idx_u31_6$i32",
            "$receiver5$pshape",
            "$pshape",
            "$sig",
            "$spec_b_i32",
            "$generic",
            "$some_later_kind",
        ] {
            let ir = format!(
                r#"
declare void @may_collect()
define double @perry_method_C_put(double %x) gc "statepoint-example" {{
  call void @may_collect()
  ret double %x
}}
define internal double @"perry_method_C_put{suffix}"(double %x) alwaysinline "perry-js-frame" gc "statepoint-example" {{
  call void @may_collect()
  ret double %x
}}
define double @caller(double %x) gc "statepoint-example" {{
  %v = call double @"perry_method_C_put{suffix}"(double %x)
  ret double %v
}}
"#
            );
            let (lines, after) = chains_of(&ir, "generated_body").unwrap();
            assert_eq!(
                lines,
                format!("{INLINE_CHAIN_LINE}1\tperry_method_C_put\n"),
                "{suffix}"
            );
            // The body is gone: a chain naming it would not link.
            assert!(
                !after.contains(&format!(
                    "define internal double @\"perry_method_C_put{suffix}\""
                )),
                "{suffix}: {after}"
            );
        }
    }

    /// A body with no function the link keeps is not inlined: neither the
    /// generated name nor a public one can name its frame.
    #[test]
    fn a_body_the_link_may_not_keep_is_refused() {
        for (name, public) in [
            ("local_body", ""),
            ("perry_method_C_put$pshape", ""),
            (
                "perry_method_C_put$pshape",
                "define internal double @perry_method_C_put(double %x) { ret double %x }",
            ),
        ] {
            let ir = format!(
                r#"
declare void @may_collect()
{public}
define internal double @"{name}"(double %x) alwaysinline "perry-js-frame" gc "statepoint-example" {{
  call void @may_collect()
  ret double %x
}}
define double @caller(double %x) gc "statepoint-example" {{
  %v = call double @"{name}"(double %x)
  ret double %v
}}
"#
            );
            let (lines, after) = chains_of(&ir, "refused_body").unwrap();
            assert_eq!(lines, "", "{name}");
            assert!(
                after.contains(&format!("call double @\"{name}\"(double %x)"))
                    || after.contains(&format!("call double @{name}(double %x)")),
                "{name}: {after}"
            );
        }
    }

    /// The link keeps the generated body itself (external, or declared here
    /// and defined by another unit) and the module has no public one: the
    /// chain names the body.
    #[test]
    fn a_kept_generated_body_without_a_public_function_names_itself() {
        let ir = r#"
declare void @may_collect()
define double @"perry_method_C_put$pshape"(double %x) alwaysinline "perry-js-frame" gc "statepoint-example" {
  call void @may_collect()
  ret double %x
}
define double @caller(double %x) gc "statepoint-example" {
  %v = call double @"perry_method_C_put$pshape"(double %x)
  ret double %v
}
"#;
        let (lines, _) = chains_of(ir, "kept_body").unwrap();
        assert_eq!(
            lines,
            format!("{INLINE_CHAIN_LINE}1\tperry_method_C_put$pshape\n")
        );
    }

    /// The seam is strict: a chain through a body no kept function names
    /// fails the compile instead of failing the link.
    #[test]
    fn stamp_fails_on_a_chain_no_kept_function_names() {
        let ir = r#"
declare void @may_collect()
define internal double @local_body(double %x) alwaysinline "perry-js-frame" gc "statepoint-example" {
  call void @may_collect()
  ret double %x
}
define double @kept_body(double %x) alwaysinline "perry-js-frame" gc "statepoint-example" {
  call void @may_collect()
  ret double %x
}
define double @caller(double %x) gc "statepoint-example" {
  %v = call double @local_body(double %x)
  %w = call double @kept_body(double %v)
  ret double %w
}
"#;
        super::super::global_init(&[]);
        let context = Context::create();
        let module = super::super::parse_ir_text(&context, ir, "strict_seam").unwrap();
        let prepared = prepare(&module).unwrap();
        // Undo the refusal (the caller has its scope through `kept_body`).
        let caller = module.get_function("caller").unwrap().as_value_ref();
        let noinline = enum_kind("noinline");
        for inst in instructions(caller) {
            if is_call(inst) {
                unsafe {
                    LLVMRemoveCallSiteEnumAttribute(inst, LLVMAttributeFunctionIndex, noinline)
                };
            }
        }
        let target_name = "x86_64-unknown-linux-gnu";
        let triple = TargetTriple::create(target_name);
        let tm = Target::from_triple(&triple)
            .unwrap()
            .create_target_machine(
                &triple,
                super::super::default_cpu_for_triple(target_name),
                "",
                OptimizationLevel::None,
                RelocMode::PIC,
                CodeModel::Default,
            )
            .unwrap();
        module
            .run_passes(
                crate::linker::STATEPOINT_INLINE_PASS,
                &tm,
                PassBuilderOptions::create(),
            )
            .unwrap();
        let err = stamp(&module, &prepared, true).unwrap_err().to_string();
        assert!(err.contains("has no function the link keeps"), "{err}");
    }

    const FRAME: &str = "\"perry-js-frame\"";

    /// DUPFRAME1: the boxed entry `F` forwards to the body `F$sig`. Inlined
    /// into a caller it adds no frame: the body it enters is the call's one
    /// frame, whether physical or the next chain element.
    #[test]
    fn an_inlined_entry_adds_no_frame() {
        // The body stays a physical frame: nothing to stamp.
        let ir = format!(
            r#"
declare void @may_collect()
define internal double @"perry_method_C_put$sig"(double %x) noinline {FRAME} gc "statepoint-example" {{
  call void @may_collect()
  ret double %x
}}
define double @perry_method_C_put(double %x) alwaysinline gc "statepoint-example" {{
  %v = call double @"perry_method_C_put$sig"(double %x)
  ret double %v
}}
define double @caller(double %x) {FRAME} gc "statepoint-example" {{
  %v = call double @perry_method_C_put(double %x)
  ret double %v
}}
"#
        );
        let (lines, after) = chains_of(&ir, "entry_physical_body").unwrap();
        assert_eq!(lines, "", "{after}");
        assert!(
            !after.contains("call double @perry_method_C_put("),
            "{after}"
        );
        // The body is inlined through the entry: one chain element, not two.
        let ir = ir.replace("noinline", "alwaysinline");
        let (lines, _) = chains_of(&ir, "entry_inlined_body").unwrap();
        assert_eq!(lines, format!("{INLINE_CHAIN_LINE}1\tperry_method_C_put\n"));
    }

    /// DUPFRAME1: the body inlined into its own entry. The entry's physical
    /// frame is named by the entry's record, which is the body's function:
    /// the chain does not list the body again. A body inlined below it still
    /// is listed.
    #[test]
    fn a_body_inlined_into_its_entry_is_the_entry_frame() {
        let ir = format!(
            r#"
declare void @may_collect()
define double @leaf(double %x) alwaysinline {FRAME} gc "statepoint-example" {{
  call void @may_collect()
  ret double %x
}}
define internal double @"perry_method_C_put$sig"(double %x) alwaysinline {FRAME} gc "statepoint-example" {{
  call void @may_collect()
  %v = call double @leaf(double %x)
  ret double %v
}}
define double @perry_method_C_put(double %x) gc "statepoint-example" {{
  %v = call double @"perry_method_C_put$sig"(double %x)
  ret double %v
}}
"#
        );
        let (lines, after) = chains_of(&ir, "body_in_entry").unwrap();
        assert_eq!(lines, format!("{INLINE_CHAIN_LINE}1\tleaf\n"), "{after}");
    }

    /// A body calling its own function is a JS call: recursion through the
    /// entry keeps one frame per call (the names are those of a forwarder,
    /// the attribute tells them apart).
    #[test]
    fn a_recursive_call_through_the_entry_keeps_its_frame() {
        let ir = format!(
            r#"
declare void @may_collect()
define double @"perry_method_C_put$sig"(double %x) noinline {FRAME} gc "statepoint-example" {{
  call void @may_collect()
  ret double %x
}}
define double @perry_method_C_put(double %x) alwaysinline gc "statepoint-example" {{
  %v = call double @"perry_method_C_put$sig"(double %x)
  ret double %v
}}
define double @"perry_method_C_put$spec_f64"(double %x) alwaysinline {FRAME} gc "statepoint-example" {{
  %v = call double @perry_method_C_put(double %x)
  ret double %v
}}
define double @caller(double %x) {FRAME} gc "statepoint-example" {{
  %v = call double @"perry_method_C_put$spec_f64"(double %x)
  ret double %v
}}
"#
        );
        let (lines, _) = chains_of(&ir, "recursion").unwrap();
        assert_eq!(lines, format!("{INLINE_CHAIN_LINE}1\tperry_method_C_put\n"));
    }

    /// The guard entry of an indexed clone has no stack maps and no frame.
    /// Inlined into a caller with stack maps it takes the body with it, under
    /// a chain; its own physical function, which has no record for a chain,
    /// keeps the call.
    #[test]
    fn a_body_follows_its_forwarder_into_a_caller_with_stack_maps() {
        let ir = format!(
            r#"
declare void @may_collect()
define internal double @"perry_method_C_at$idx_u31_1$i32"(double %x) alwaysinline {FRAME} gc "statepoint-example" {{
  call void @may_collect()
  ret double %x
}}
define double @perry_method_C_at(double %x) alwaysinline {{
  %v = call double @"perry_method_C_at$idx_u31_1$i32"(double %x)
  ret double %v
}}
define double @caller(double %x) {FRAME} gc "statepoint-example" {{
  %v = call double @perry_method_C_at(double %x)
  ret double %v
}}
"#
        );
        let (lines, after) = chains_of(&ir, "forwarder").unwrap();
        assert_eq!(
            lines,
            format!("{INLINE_CHAIN_LINE}1\tperry_method_C_at\n"),
            "{after}"
        );
        // One call of the body is left: the forwarder's own.
        let body_call = "call double @\"perry_method_C_at$idx_u31_1$i32\"(";
        assert_eq!(after.matches(body_call).count(), 1, "{after}");
        let caller = after.split("@caller(").nth(1).unwrap();
        assert!(!caller.contains("call double @"), "{after}");
    }
}
