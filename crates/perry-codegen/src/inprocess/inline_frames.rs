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
//! Three steps, all in this process (the external `opt` path never inlines
//! a body that can record frames: admission requires `supported`):
//! - [`prepare`], before `always-inline`: a line-0 subprogram on every
//!   inlinable body and every function that calls one, a line-0 location on
//!   every instruction of them that has none (the inliner then gives each
//!   cloned instruction an `inlinedAt` chain), `nomerge` on every call in an
//!   inlinable body that can record frames, and call-site `noinline` where a
//!   chain could not be recorded (a caller without stack maps, or a function
//!   past [`MAX_INLINE_CHAINS`] chains): such a body is refused, never
//!   inlined without its frames.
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
use llvm_sys::core::*;
use llvm_sys::debuginfo::*;
use llvm_sys::prelude::*;
use llvm_sys::LLVMAttributeFunctionIndex;
use std::collections::{HashMap, HashSet};

/// What [`prepare`] did, for [`stamp`] and [`finish`].
pub(super) struct Prepared {
    /// Scope (subprogram or lexical block) -> its function's name.
    scopes: HashMap<usize, String>,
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

fn has_stack_maps(f: LLVMValueRef) -> bool {
    unsafe {
        let gc = LLVMGetGC(f);
        !gc.is_null() && std::ffi::CStr::from_ptr(gc).to_bytes() == b"statepoint-example"
    }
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
    let ctx = unsafe { LLVMGetModuleContext(module.as_mut_ptr()) };
    let noinline = unsafe { LLVMCreateEnumAttribute(ctx, enum_kind("noinline"), 0) };
    let nomerge = unsafe { LLVMCreateEnumAttribute(ctx, enum_kind("nomerge"), 0) };

    // Bodies with a call that can record frames, and `nomerge` on those calls:
    // two such calls inlined into one caller must keep their own records.
    let mut recording: HashSet<usize> = HashSet::new();
    for &f in &all {
        if !inlinable.contains(&(f as usize)) {
            continue;
        }
        for inst in instructions(f) {
            if may_record(inst) {
                recording.insert(f as usize);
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
    for (f, calls) in &sites {
        let stack_maps = has_stack_maps(*f);
        for &(call, callee) in calls {
            let records = recording.contains(&(callee as usize));
            let cost = 1 + bound(callee as usize, &callee_map, &mut memo, &mut HashSet::new());
            // Refused: a caller without stack maps has no record to carry the
            // chain, and a function past the chain limit cannot name more.
            if records && (!stack_maps || cost > budget) {
                unsafe { LLVMAddCallSiteAttribute(call, LLVMAttributeFunctionIndex, noinline) };
                refused += 1;
                continue;
            }
            budget = budget.saturating_sub(cost);
            scoped.insert(*f as usize);
        }
    }
    if refused > 0 && std::env::var_os("PERRY_INLINE_FRAMES_STATS").is_some() {
        eprintln!(
            "[perry] inline frames: {refused} inline sites refused (no stack maps or chain limit)"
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
        strip: !had_debug,
    })
}

/// The function a chain names for inlined body `name`: an ABI clone (`F$sig`,
/// `F$spec_*`, `F$generic`) runs the same JS function as `F`, so its frame is
/// `F`'s (`artifact_display_names` names clone frames by the same rule). The
/// chain references `F`, which the program keeps anyway, rather than the
/// clone, which inlining may leave dead and a reference would keep in the
/// binary.
fn frame_function(module: &Module<'_>, name: &str) -> String {
    let base = name.strip_suffix("$sig").or_else(|| {
        let (base, suffix) = name.split_once('$')?;
        (suffix.starts_with("spec_") || suffix == "generic").then_some(base)
    });
    match base {
        Some(base) if module.get_function(base).is_some() => base.to_string(),
        _ => name.to_string(),
    }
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
            let chain: Vec<String> = chain.iter().map(|n| frame_function(module, n)).collect();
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
    if std::env::var_os("PERRY_INLINE_FRAMES_STATS").is_some() && stamped > 0 {
        eprintln!(
            "[perry] inline frames: {stamped} inlined calls stamped, {} chains",
            lines.lines().count()
        );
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
