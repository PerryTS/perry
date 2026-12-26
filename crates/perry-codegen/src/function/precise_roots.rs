//! Precise GC roots lowered onto the native frame (#7173 / #7174).
//!
//! Split out of `function.rs` only because of the 2,000-line cap; this is the
//! statepoint/RS4GC half of the module and nothing else moved with it. The
//! entry points are [`lower_precise_roots_to_native_stack`] and
//! [`retype_landing_pads_for_statepoints`], both called from
//! `LlFunction::serialize`.

mod decode_fold;
pub(super) mod reload_reuse;
mod remat;

use super::ir_line::{Body, Edit, Line, Name, Op, Site, Ty};

/// The identity barrier every root reload passes through (#9499).
///
/// A root slot is a `ptr addrspace(1)` alloca, so the value read back out of it
/// is a GC pointer — and the reload's `ptrtoint` composed with the *next*
/// root push's `inttoptr` folds, under InstCombine, straight back to the
/// `gc.relocate` the first push produced. That makes ONE `ptr addrspace(1)`
/// SSA value the statepoint operand at two different safepoints, with a HOLE
/// in between (the value lives in a plain non-root alloca while it is not
/// rooted). LLVM's statepoint lowering assumes the opposite: `findPreviousSpillSlot`
/// treats "spill location is known for gc relocates" as permanent, so at the
/// second safepoint it re-reads the FIRST safepoint's stack slot without
/// re-storing — and that slot has been recycled for another statepoint's
/// operand in the hole. The reload then hands the consuming call a completely
/// different live object. Measured on `map.set(messageId, response => …)`
/// (#9499): the key stored was the closure allocated three lines earlier.
///
/// The barrier states the thing that is actually true and that the fold denies:
/// **a value read out of a root slot is an ordinary NaN-boxed datum, not the
/// GC reference it came from.** Re-rooting it must mint a fresh statepoint
/// operand with its own spill slot, not re-identify it with a relocation from
/// an earlier safepoint.
///
/// An empty `asm` with a tied `"=r,0"` operand: the standard register-level
/// identity, zero machine instructions, and — unlike every pure IR spelling —
/// something InstCombine cannot see through, so it can no longer read
/// `inttoptr(ptrtoint X)` as an identity pair. The input is the managed
/// pointer itself and the output its ordinary i64 bits: the tied register
/// crosses that representation boundary without a redundant `ptrtoint`.
/// Keeping the pointer-typed input also preserves RS4GC liveness when LLVM
/// simplifies integer consumers. Marked `"gc-leaf-function"` so
/// RS4GC does not try to wrap the asm itself in a statepoint (which it rejects
/// outright: "Cannot take the address of an inline asm!").
///
/// `freeze i64` was tried first and is the prettier spelling — not a call, so
/// the element-shape fast clones stay textually call-free. It is REJECTED on
/// evidence: with `freeze` the reduced fixtures still pass but the real MCP SDK
/// client throws `TypeError: value is not a function` on every run, where the
/// `asm` form connects. Do not "simplify" this back to `freeze` without
/// re-running `secret-tests`' MCP anchor end to end.
pub(super) const ROOT_RELOAD_LAUNDER: &str = "call i64 asm \"\", \"=r,0\"";

/// The identity every root STORE passes through: the launder's other
/// direction, NaN-boxed `i64` bits in, the `ptr addrspace(1)` root out.
///
/// A root is a GC reference only between this box and the launder that reads
/// it back. With a plain `inttoptr` here that boundary is transparent from the
/// box side: InstCombine rewrites `phi(inttoptr a, inttoptr b)` into
/// `inttoptr(phi i64 a, b)` and sinks the cast to its use, so a root's bits can
/// cross a call as an untracked `i64` and RS4GC relocates nothing. Today that
/// is harmless only because RS4GC runs before any such fold; declaring the GC
/// address space non-integral (`ni:1`) does not stop it (the fold produces the
/// same bytes with or without it). A call result is opaque to every fold and
/// is a base pointer to RS4GC, so the reference stays an `addrspace(1)` value
/// from its creation to the rewrite, whatever runs in between.
///
/// No memory attribute: like the launder, the box must not be CSE'd, hoisted
/// or sunk before the rewrite. `nounwind`, so that inlining a body into a
/// `try` keeps the box a `call`: without it the inliner turns the asm into
/// an `invoke`, which the lowering after the rewrite does not take back to
/// a cast (measured: 8 boxes left in ui.ts's final IR). Once the rewrite has
/// placed its relocations the box has done its job, and [`lower_root_boxes_text`] (external `opt`) or
/// `inprocess::root_box` turns it back into the `inttoptr` it replaces, so
/// the optimizer after the rewrite, and the final code, see the old form.
pub(crate) const ROOT_BOX: &str = "call ptr addrspace(1) asm \"\", \"=r,0\"";

/// `{result} = <box>(i64 {bits})`, the one spelling every root store uses.
pub(crate) fn root_box(result: &str, bits: &str) -> String {
    format!("{result} = {ROOT_BOX}(i64 {bits}) nounwind \"gc-leaf-function\"")
}

/// The `(result, bits)` of a [`root_box`] line, in either the front end's
/// spelling or the one LLVM prints after the rewrite (`#N` attribute group,
/// possibly `tail`).
pub(crate) fn parse_root_box(line: &str) -> Option<(&str, &str)> {
    let (result, rhs) = line.trim().split_once(" = ")?;
    Some((result, root_box_operand(rhs)?))
}

/// The boxed bits when `rhs` (the text right of ` = `) is a root box.
pub(crate) fn root_box_operand(rhs: &str) -> Option<&str> {
    let rhs = rhs.trim();
    let operand = rhs
        .strip_prefix("tail ")
        .unwrap_or(rhs)
        .strip_prefix(ROOT_BOX)?
        .strip_prefix("(i64 ")?;
    let bits = &operand[..argument_end(operand)?];
    Some(bits.trim())
}

/// Byte offset of the `)` that closes an argument list whose `(` was just
/// consumed: the operand may be a constant expression with its own
/// parentheses (`ptrtoint (ptr @g to i64)`) or a quoted name (`%"a)b"`).
fn argument_end(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut quoted = false;
    for (i, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '(' => depth += 1,
            ')' if depth == 0 => return Some(i),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Text that marks a root box that is still in the IR, in any call form
/// (`call`, `tail call`, `invoke`): the type, the empty asm and its tie.
const ROOT_BOX_SIGNATURE: &str = "ptr addrspace(1) asm \"\", \"=r,0\"";

/// The functions of printed IR that still hold a root box, one entry per
/// box. After the lowering this is empty unless a box became an `invoke`
/// (only a box without `nounwind` inlined into a `try` does), which the
/// lowering leaves in place.
pub(crate) fn root_boxes_left_text(ir: &str) -> Vec<String> {
    let mut function = "";
    let mut left = Vec::new();
    for line in ir.lines() {
        if let Some(rest) = line.strip_prefix("define ") {
            function = rest
                .split_once('@')
                .and_then(|(_, name)| name.split_once('('))
                .map_or("", |(name, _)| name);
        } else if line.contains(ROOT_BOX_SIGNATURE) {
            left.push(function.to_string());
        }
    }
    left
}

/// The policy for a box that survives the lowering. It is still correct (a
/// call result is a base, and the rewrite has already relocated around it),
/// only opaque to the optimizer and to llc. Debug builds treat it as a
/// codegen bug and fail with the function names; release builds compile on
/// and warn once with the count.
pub(crate) fn check_root_boxes_left(functions: &[String]) -> anyhow::Result<()> {
    if functions.is_empty() {
        return Ok(());
    }
    let mut names: Vec<&str> = functions.iter().map(String::as_str).collect();
    names.dedup();
    let message = format!(
        "{} GC root box(es) survived the lowering after rewrite-statepoints-for-gc \
         (an `invoke` of the box: it lost `nounwind`) in: {}",
        functions.len(),
        names.join(", ")
    );
    if cfg!(debug_assertions) {
        return Err(anyhow::anyhow!("perry codegen bug: {message}"));
    }
    eprintln!("[perry] warning: {message}");
    Ok(())
}

/// After the statepoint rewrite: every root box becomes the plain
/// `inttoptr` again (the external `opt` path; it prints text).
pub(crate) fn lower_root_boxes_text(ir: &str) -> String {
    if !ir.contains(ROOT_BOX) {
        return ir.to_string();
    }
    let mut out = String::with_capacity(ir.len());
    for line in ir.lines() {
        match parse_root_box(line) {
            Some((result, bits)) => out.push_str(&format!(
                "  {result} = inttoptr i64 {bits} to ptr addrspace(1)\n"
            )),
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

/// Rewrite one root-alloca access (a whole `store`/`load` of `i64`/`double`
/// whose pointer operand is a root) into its `ptr addrspace(1)` form. `false`
/// when the line is not such an access; the caller then falls through to the
/// fail-closed scan.
///
/// A load or store that carries anything behind its pointer (`, align 8`) is
/// no [`Op::Load`] / [`Op::Store`] and still falls through.
fn rewrite_root_access(
    out: &mut Edit<'_>,
    line: &Line,
    is_root: impl Fn(Name) -> bool,
    cast_counter: &mut usize,
) -> bool {
    let body = out.body();
    let text = match line.op {
        Op::Store { ty, value, ptr, .. } if is_root(ptr) => {
            let (null, cast, to) = match ty {
                Ty::I64 => ("0", "or i64", ", 9222527611924643840"),
                Ty::Double => ("0.0", "bitcast double", " to i64"),
                _ => return false,
            };
            let (value, ptr) = (body.str(value), body.name(ptr));
            if value == null {
                format!("  store ptr addrspace(1) null, ptr %{ptr}\n")
            } else {
                *cast_counter += 1;
                let n = *cast_counter;
                format!(
                    "  %rs4gc.b{n} = {cast} {value}{to}\n  {}\n  store ptr addrspace(1) %rs4gc.s{n}, ptr %{ptr}\n",
                    root_box(&format!("%rs4gc.s{n}"), &format!("%rs4gc.b{n}"))
                )
            }
        }
        Op::Load { ty, ptr } if is_root(ptr) => {
            let Some(result) = line.result else {
                return false;
            };
            let (decode, mask) = match ty {
                Ty::I64 => ("and i64", ", 281474976710655"),
                Ty::Double => ("bitcast i64", " to double"),
                _ => return false,
            };
            let (result, ptr) = (body.name(result), body.name(ptr));
            format!(
                "  %{result}.rs4p = load ptr addrspace(1), ptr %{ptr}\n  %{result}.rs4o = {ROOT_RELOAD_LAUNDER}(ptr addrspace(1) %{result}.rs4p) \"gc-leaf-function\"\n  %{result} = {decode} %{result}.rs4o{mask}\n"
            )
        }
        _ => return false,
    };
    out.push(&text);
    true
}

/// Lower the shadow-slot directives and the accesses of `root_ptrs` to RS4GC's
/// input form. `false`, with the body half rewritten, when a root is used in a
/// way the lowering does not know.
///
/// Linear in the function text: every per-line decision reads the line's
/// parsed form and a flag per name. `equivalence_tests` pins this against the
/// previous per-root form on generated functions, so the output is identical
/// by test, not by argument.
fn lower_roots_for_rs4gc(
    gc: &crate::gc_call_effects::GcEffects,
    body: &mut Body,
    root_ptrs: &[Name],
) -> bool {
    let mut roots = vec![false; body.name_count()];
    for root in root_ptrs {
        roots[root.index()] = true;
    }
    // The audited table's verdict per callee, asked at its first call.
    let mut audited: Vec<Option<bool>> = vec![None; body.name_count()];
    let is_root = |name: Name| roots[name.index()];
    let mut cast_counter = 0usize;
    let mut known = true;

    body.rewrite(|out, _, line| {
        if matches!(line.op, Op::ShadowBind { .. } | Op::ShadowSet) {
            return;
        }

        // Root-alloca definition: retype + null-init (mem2reg needs a
        // dominating definition for paths that read before the first bind,
        // same reason the i64 zero-init existed).
        // Root locals are emitted as `alloca double` (the NaN-box home) or
        // occasionally `alloca i64`; both become an addrspace(1) slot.
        if let (Op::Alloca(_), Some(reg)) = (line.op, line.result.filter(|&reg| is_root(reg))) {
            let reg = out.body().name(reg);
            let text = format!(
                "  %{reg} = alloca ptr addrspace(1)\n  store ptr addrspace(1) null, ptr %{reg}\n"
            );
            return out.push(&text);
        }

        if rewrite_root_access(out, &line, is_root, &mut cast_counter) {
            return;
        }

        // Fail closed: any other appearance of a root alloca name.
        if !root_ptrs.is_empty() && out.body().mentions(&line).iter().any(|m| is_root(m.name)) {
            known = false;
        }

        // Audited non-collecting callees become RS4GC leaf calls: the pass
        // will not treat them as safepoints, transferring the call-effect
        // table wholesale. AllocNoReentry keeps its contract gating.
        // Inline asm must be marked leaf explicitly: RS4GC otherwise rewrites
        // it into a statepoint whose callee is the asm value, which the
        // verifier rejects outright ("Cannot take the address of an inline
        // asm!"). Found on the Claude Code bundle, where other codegen paths
        // emit zero-instruction asm barriers.
        // A slow arm's call says `cold` after its argument list
        // (`LlBlock::push_inst`); it is the same call for the leaf mark.
        //
        // An `invoke` gets the verdict of a call (#11500): inside a `try` the
        // same audited helper is emitted as `invoke`, and a callee that cannot
        // collect cannot collect on either successor. Its attribute goes
        // behind the argument list, BEFORE `to label` ([`Site::end`]).
        // A site that already carries an attribute, a leaf mark emitted by
        // `call_gc_leaf` among them, is not `bare` and is left alone.
        match line.op {
            Op::Call(site)
                if site.bare
                    && !site.fixed_tail
                    && (site.asm || audited_leaf_site(gc, out.body(), &site, &mut audited)) =>
            {
                out.push_leaf_marked(line, site.end)
            }
            _ => out.keep(line),
        }
    });
    known
}

/// Whether `site` calls a function of the audited table directly.
fn audited_leaf_site(
    gc: &crate::gc_call_effects::GcEffects,
    body: &Body,
    site: &Site,
    audited: &mut [Option<bool>],
) -> bool {
    let Some(callee) = site.callee.filter(|_| site.plain_type) else {
        return false;
    };
    *audited[callee.index()].get_or_insert_with(|| {
        body.global(callee)
            .is_some_and(|callee| !callee.contains('-') && audited_leaf_callee(gc, callee))
    })
}

/// Whether the audited call-effect table lets RS4GC skip the safepoint at a
/// direct call of `callee`. `AllocNoReentry` keeps its contract gating.
fn audited_leaf_callee(gc: &crate::gc_call_effects::GcEffects, callee: &str) -> bool {
    let leaf = match gc.classify_direct_callee(callee) {
        crate::gc_call_effects::GcCallEffect::CannotCollect => true,
        crate::gc_call_effects::GcCallEffect::AllocNoReentry => {
            crate::codegen::helpers::gc_safepoint_only_contract_enabled()
        }
        crate::gc_call_effects::GcCallEffect::Unknown => false,
    };
    leaf && !callee.starts_with("llvm.")
}

/// Lower this function's shadow-slot binding IR into RS4GC's input form.
///
/// There is one native-root backend. The explicit statepoint bridge — Perry
/// rewriting its own IR text into `gc.statepoint` calls with hand-emitted
/// relocations — is gone. It was strictly weaker than RS4GC (it could not root
/// an `invoke`, so it refused try-carrying functions outright) and it survived
/// only as this path's fallback. Measured before removing it: **1,574 functions
/// across `test-drizzle-pg` and the gc-ratchet probes all lowered as `rs4gc`,
/// none fell back.** A fallback nothing takes is an untested configuration,
/// which is exactly what the GC knob kill-policy exists to prevent.
///
/// A bail is therefore a hard failure, not a silent downgrade: if the
/// recognizer meets a root-alloca use it does not understand, anything else
/// would emit a frame whose roots the collector cannot find.
pub(super) fn lower_precise_roots_to_native_stack(
    gc: &crate::gc_call_effects::GcEffects,
    body: &mut Body,
    function_name: &str,
    slot_count: u32,
) {
    // A logical shadow slot can be rebound to a different physical alloca when
    // disjoint source scopes reuse one LocalId (for example, the synthetic
    // locals produced by `using` lowering). The runtime shadow stack needs only
    // the currently bound address, but RS4GC roots physical allocas, so retain
    // every address ever bound to the logical slot. Each is null-initialized
    // below, making an inactive scope's alloca a harmless conservative root.
    let mut roots: Vec<Vec<Name>> = vec![Vec::new(); slot_count as usize];
    for line in body.lines() {
        if let Op::ShadowBind { slot, ptr } = line.op {
            if let Some(slot_roots) = roots.get_mut(slot as usize) {
                if !slot_roots.contains(&ptr) {
                    slot_roots.push(ptr);
                }
            }
        }
    }

    let mut root_ptrs: Vec<Name> = roots.into_iter().flatten().collect();

    // Slots that only ever hold a copy of an immutable, collector-rewritten
    // global (string-literal handles, class-keys arrays) are re-read from that
    // global at each use instead of being relocated. See `remat.rs` for the
    // conditions; a slot that fails any of them stays a root below.
    let remat_plans = remat::plan(body, &root_ptrs);
    if !remat_plans.is_empty() {
        remat::apply(body, &remat_plans);
        root_ptrs.retain(|ptr| remat_plans.get(*ptr).is_none());
    }

    let report = crate::statepoint_report::enabled().then(|| {
        crate::statepoint_report::FunctionRecord::new(
            function_name,
            "rs4gc",
            slot_count,
            root_ptrs.len(),
        )
    });

    // Runs BEFORE any empty-roots early return on purpose: a function can
    // reserve slots (so it carries `gc "statepoint-example"`) yet bind none,
    // and still contain inline asm that RS4GC would rewrite into an invalid
    // statepoint. Found on the Claude Code bundle, where an early return
    // skipped leaf-marking and the verifier aborted with "Cannot take the
    // address of an inline asm!".
    if !lower_roots_for_rs4gc(gc, body, &root_ptrs) {
        panic!(
            "perry: native-root lowering could not recognise a root-alloca use in @{} \
             ({} root slots). This used to fall back to the explicit statepoint bridge, \
             which is gone; emitting anything else would produce a frame whose roots the \
             collector cannot find. Report the function shape on #7174.",
            function_name,
            root_ptrs.len(),
        );
    }
    if let Some(mut report) = report {
        report.note_call(root_ptrs.len());
        crate::statepoint_report::record(report);
    }
    // A reload decoded only to address a field becomes one `add`,
    // which saves an instruction and changes no address.
    if crate::linker::builds_for_speed() {
        decode_fold::fuse_reload_decode_offsets(body);
    }
}

/// [`lower_precise_roots_to_native_stack`] from text to text.
#[cfg(test)]
fn lower_text(
    gc: &crate::gc_call_effects::GcEffects,
    ir: &str,
    function_name: &str,
    slot_count: u32,
) -> String {
    let mut body = Body::parse(ir.to_string());
    lower_precise_roots_to_native_stack(gc, &mut body, function_name, slot_count);
    body.into_text()
}

#[cfg(test)]
mod tests {
    use super::lower_text as lower_precise_roots_to_native_stack;

    /// #8132: the audited capture/box accessors must not become statepoints;
    /// box allocation remains a statepoint.
    /// On the bundled-module-factory shape they were ~45% of one function's
    /// 5.5k statepoints, each relocating every live GC value (~259 mean).
    ///
    /// The unknown callee beside them is the discriminating control: it MUST
    /// be statepoint-wrapped, so this test fails in both directions — a leaf
    /// marking that stops being applied (extra statepoints, the direct-call
    /// assertions break) and an over-rotation that leafs everything (the
    /// control's statepoint disappears).
    #[test]
    fn audited_capture_and_box_accessors_take_no_statepoint() {
        let _native = crate::codegen::helpers::NativeRootsPin::native();
        let target = crate::codegen::default_target_triple();
        let mut module = crate::module::LlModule::new(target.clone());
        use crate::types::{I32, I64, PTR, VOID};
        module.declare_function("js_shadow_slot_bind", VOID, &[I32, PTR]);
        module.declare_function("js_closure_get_capture_bits", I64, &[I64, I32]);
        // The setter probed here is the i32 box store, not `js_closure_set_capture_bits`: the
        // generated table proves that one can flush a deferred collection (#11523).
        module.declare_function("js_i32_box_set", VOID, &[I64, I32]);
        module.declare_function("js_box_alloc_bits", I64, &[I64]);
        module.declare_function("js_box_set_bits", VOID, &[I64, I64]);
        module.declare_function("js_map_alloc", I64, &[I32]);

        let function = module.define_function("leaf_probe", I64, vec![]);
        function.enable_shadow_frame(0);
        let idx = function
            .reserve_shadow_slot()
            .expect("native pin reserves a precise-root slot");
        let root = function.alloca_entry(I64);
        function.entry_allocas_push_store(I64, "0", &root);
        function.entry_setup_call_void(
            "js_shadow_slot_bind",
            &[(I32, &idx.to_string()), (PTR, &root)],
        );
        let entry = function.create_block("entry");
        let dynamic = entry.call(I64, "js_map_alloc", &[(I32, "0")]);
        entry.store(I64, &dynamic, &root);
        // The box allocation is a statepoint; the following audited accessors
        // are leaves, with the root live across each call.
        let box_ptr = entry.call(I64, "js_box_alloc_bits", &[(I64, "0")]);
        entry.call_void("js_box_set_bits", &[(I64, &box_ptr), (I64, "1")]);
        let cap = entry.call(
            I64,
            "js_closure_get_capture_bits",
            &[(I64, "0"), (I32, "0")],
        );
        entry.call_void("js_i32_box_set", &[(I64, &box_ptr), (I32, "0")]);
        // Control: an unaudited callee stays a genuine safepoint.
        let unknown = entry.call(I64, "js_map_alloc", &[(I32, "1")]);
        let live = entry.load(I64, &root);
        let acc = entry.xor(I64, &live, &cap);
        let acc = entry.xor(I64, &acc, &box_ptr);
        let acc = entry.xor(I64, &acc, &unknown);
        entry.ret(I64, &acc);

        let rewritten =
            crate::inprocess::statepoint_rewritten_ir(&module.to_ir(), &target, "leaf_probe")
                .expect("leaf probe must survive RS4GC");
        // Both js_map_alloc calls and js_box_alloc_bits become statepoints.
        assert_eq!(
            rewritten
                .matches("@llvm.experimental.gc.statepoint")
                .count(),
            // declaration + two map allocations + one GC box allocation
            4,
            "map and box allocations must be statepoints:\n{rewritten}"
        );
        for direct in [
            "call void @js_box_set_bits(",
            "call i64 @js_closure_get_capture_bits(",
            "call void @js_i32_box_set(",
        ] {
            assert!(
                rewritten.contains(direct),
                "audited accessor must remain a direct call ({direct}):\n{rewritten}"
            );
        }
        assert!(
            !rewritten.contains("= call i64 @js_map_alloc("),
            "the control callee must be statepoint-wrapped, not direct:\n{rewritten}"
        );
    }

    /// #11500: inside a `try` a leaf callee reached through an `invoke` must
    /// not be a full statepoint (the call-only classification left 164k of 291k
    /// `js_closure_get_capture_bits` sites on one real bundle that way).
    ///
    /// The callee is a leaf function the module defines itself. A runtime
    /// symbol cannot be the subject any more: `nothrow_callee` reads the
    /// generated `throws` column, every Leaf runtime symbol is `throws=no`,
    /// and so a Leaf runtime callee is a plain `call` inside a `try`. A
    /// module-defined callee has no table row and is judged may-throw at
    /// emission, so it is still an `invoke`, and the render pass marks it
    /// leaf.
    ///
    /// Built the way `lower_try` builds a body — personality, an active EH
    /// scope, a landing pad — so the helper takes the real invoke path rather
    /// than a hand-written line. The collecting control inside the SAME try
    /// body is also an invoke and must stay a statepoint, so this fails in
    /// both directions, as the #8132 test above does.
    ///
    /// Sabotage: marking only `call` sites in `lower_roots_for_rs4gc` turns
    /// the accessor into a third statepoint.
    #[test]
    fn audited_accessor_invoke_inside_try_takes_no_statepoint() {
        let _native = crate::codegen::helpers::NativeRootsPin::native();
        let target = crate::codegen::default_target_triple();
        let mut module = crate::module::LlModule::new(target.clone());
        use crate::types::{I32, I64, PTR, VOID};
        module.declare_personality();
        module.declare_function("js_shadow_slot_bind", VOID, &[I32, PTR]);
        module.declare_function("js_map_alloc", I64, &[I32]);

        let leaf_callee = module.define_function("try_probe_leaf_callee", I64, vec![]);
        leaf_callee.create_block("entry");
        leaf_callee.block_mut(0).expect("leaf entry").ret(I64, "7");

        let function = module.define_function("try_leaf_probe", I64, vec![]);
        function.personality = Some("perry_eh_personality");
        function.enable_shadow_frame(0);
        let idx = function
            .reserve_shadow_slot()
            .expect("native pin reserves a precise-root slot");
        let root = function.alloca_entry(I64);
        function.entry_allocas_push_store(I64, "0", &root);
        function.entry_setup_call_void(
            "js_shadow_slot_bind",
            &[(I32, &idx.to_string()), (PTR, &root)],
        );
        function.create_block("entry");
        let body = function.create_block("try.body").label.clone();
        let lpad = function.create_block("eh.lpad").label.clone();

        let entry = function.block_mut(0).expect("entry block");
        let dynamic = entry.call(I64, "js_map_alloc", &[(I32, "0")]);
        entry.store(I64, &dynamic, &root);
        entry.br(&body);

        function.push_eh_scope(lpad.clone());
        let try_body = function.block_mut(1).expect("try body");
        // The leaf callee, with the root live across it.
        let cap = try_body.call(I64, "try_probe_leaf_callee", &[]);
        // Control: an unaudited callee in the same try body.
        let unknown = try_body.call(I64, "js_map_alloc", &[(I32, "1")]);
        let live = try_body.load(I64, &root);
        let acc = try_body.xor(I64, &live, &cap);
        let acc = try_body.xor(I64, &acc, &unknown);
        try_body.ret(I64, &acc);
        function.pop_eh_scope();

        let pad = function.block_mut(2).expect("landing pad");
        let lp = pad.next_reg();
        pad.emit_raw(format!("{lp} = landingpad {{ ptr, i32 }} catch ptr null"));
        pad.ret(I64, "0");

        let ir = module.to_ir();
        // Subject check: both try-body calls really are invokes, or the
        // assertions below say nothing about the invoke arm.
        for invoke in [
            "invoke i64 @try_probe_leaf_callee(",
            "invoke i64 @js_map_alloc(",
        ] {
            assert!(ir.contains(invoke), "fixture must emit `{invoke}`:\n{ir}");
        }

        let rewritten = crate::inprocess::statepoint_rewritten_ir(&ir, &target, "try_leaf_probe")
            .expect("try leaf probe must survive RS4GC");
        assert!(
            rewritten.contains("invoke i64 @try_probe_leaf_callee("),
            "#11500: the leaf callee must remain a direct invoke, not a \
             statepoint:\n{rewritten}"
        );
        assert_eq!(
            rewritten
                .matches("@llvm.experimental.gc.statepoint")
                .count(),
            // one declare line + the entry call + the control invoke
            3,
            "only the two unaudited js_map_alloc sites may be statepoints:\n{rewritten}"
        );
        assert!(
            rewritten.lines().any(|line| line.contains("invoke token")
                && line.contains("@llvm.experimental.gc.statepoint")),
            "the control invoke must be statepoint-wrapped, keeping its unwind \
             edge:\n{rewritten}"
        );
        assert!(
            !rewritten.contains("invoke i64 @js_map_alloc("),
            "the control callee must be statepoint-wrapped, not direct:\n{rewritten}"
        );
    }

    /// #11500, at the text level: where the attribute goes on an invoke, and
    /// what is left alone. Appending at end of line (the call arm's placement)
    /// would be a parse error; a site that already carries the attribute —
    /// `call_gc_leaf` emits invokes that way — must not be marked twice.
    #[test]
    fn invoke_leaf_marking_places_the_attribute_before_the_successors() {
        let ir = "define i64 @f() {\n\
                  entry:\n\
                  \x20 %a = invoke i64 @js_closure_get_capture_bits(i64 0, i32 0) to label %ok1 unwind label %pad\n\
                  ok1:\n\
                  \x20 invoke void @js_box_set_bits(i64 %a, i64 1) to label %ok2 unwind label %pad\n\
                  ok2:\n\
                  \x20 %b = invoke i64 @js_map_alloc(i32 0) to label %ok3 unwind label %pad\n\
                  ok3:\n\
                  \x20 %c = invoke i64 @js_closure_get_capture_bits(i64 0, i32 1) \"gc-leaf-function\" to label %ok4 unwind label %pad\n\
                  ok4:\n\
                  \x20 invoke void asm sideeffect \"\", \"\"() to label %ok5 unwind label %pad\n\
                  ok5:\n\
                  \x20 ret i64 %b\n\
                  pad:\n\
                  \x20 %lp = landingpad { ptr, i32 } catch ptr null\n\
                  \x20 ret i64 0\n\
                  }\n";
        let lowered =
            lower_precise_roots_to_native_stack(crate::gc_call_effects::test_effects(), ir, "f", 0);
        for expected in [
            "  %a = invoke i64 @js_closure_get_capture_bits(i64 0, i32 0) \"gc-leaf-function\" to label %ok1 unwind label %pad\n",
            "  invoke void @js_box_set_bits(i64 %a, i64 1) \"gc-leaf-function\" to label %ok2 unwind label %pad\n",
            // Unknown callee: a genuine safepoint, untouched.
            "  %b = invoke i64 @js_map_alloc(i32 0) to label %ok3 unwind label %pad\n",
            // Already marked: exactly once.
            "  %c = invoke i64 @js_closure_get_capture_bits(i64 0, i32 1) \"gc-leaf-function\" to label %ok4 unwind label %pad\n",
            // Inline asm: RS4GC cannot wrap it, same as the call arm.
            "  invoke void asm sideeffect \"\", \"\"() \"gc-leaf-function\" to label %ok5 unwind label %pad\n",
        ] {
            assert!(
                lowered.contains(expected),
                "expected line `{}`:\n{lowered}",
                expected.trim_end()
            );
        }
        assert_eq!(
            lowered.matches("\"gc-leaf-function\"").count(),
            4,
            "one mark per leaf site, none on the control:\n{lowered}"
        );
    }

    /// #9499, at the level the defect actually lives.
    ///
    /// A value is rooted, released, parked in a PLAIN (non-root) alloca across
    /// another safepoint, then rooted AGAIN. Without the launder, the second
    /// push's `inttoptr` composes with the first reload's `ptrtoint` and
    /// InstCombine folds the pair away, so the third safepoint's `gc-live`
    /// operand IS the `gc.relocate` the first safepoint produced — one GC value
    /// serving two statepoints with a hole in between. SelectionDAG's
    /// `findPreviousSpillSlot` then re-reads the first safepoint's stack slot
    /// without re-storing, and that slot was recycled for the intervening
    /// statepoint's operand.
    ///
    /// The assertion names the VALUE: no operand of the LAST statepoint may be
    /// a register defined by a `gc.relocate`, because in this fixture the value
    /// demonstrably left the GC domain in between.
    ///
    /// Sabotage: reverting `rewrite_root_access`'s two load arms to the bare
    /// `ptrtoint` form fails this with the relocate's own name in the final
    /// `gc-live` bundle.
    #[test]
    fn a_re_rooted_value_is_not_the_earlier_relocate() {
        let ir = r#"declare void @js_shadow_slot_bind(i32, ptr)
declare i64 @may_collect()

define i64 @f(i64 %v) gc "statepoint-example" {
entry:
  %slot = alloca i64
  store i64 0, ptr %slot
  %park = alloca i64
  store i64 0, ptr %park
  call void @js_shadow_slot_bind(i32 0, ptr %slot)
  store i64 %v, ptr %slot
  %c1 = call i64 @may_collect()
  %r1 = load i64, ptr %slot
  store i64 0, ptr %slot
  store i64 %r1, ptr %park
  %c2 = call i64 @may_collect()
  %r2 = load i64, ptr %park
  store i64 %r2, ptr %slot
  %c3 = call i64 @may_collect()
  %r3 = load i64, ptr %slot
  store i64 0, ptr %slot
  ret i64 %r3
}
"#;
        let lowered =
            lower_precise_roots_to_native_stack(crate::gc_call_effects::test_effects(), ir, "f", 1);
        // THE discriminating clause: reverting `rewrite_root_access`'s two load
        // arms fails here. The RS4GC-level clauses below are the structural
        // companion — they show WHY the launder is needed (the second
        // safepoint's operand is a fresh `inttoptr`, not the first's relocate)
        // — but they do not by themselves discriminate, because the fold this
        // guards against happens in the `-Os` pipeline that runs after the
        // rewrite, not inside it. The end-to-end discriminator is
        // `tests/parity/language/object/rooted-key-across-closure-alloc.ts`.
        assert!(
            lowered.contains("asm \"\", \"=r,0\""),
            "every root reload must be laundered:\n{lowered}"
        );

        // InstCombine is appended on purpose: the fold this guards against does
        // NOT happen in the shipped rewrite pipeline (`mem2reg,sccp`), it
        // happens in the `-Os` pipeline that runs AFTER it. Running one
        // InstCombine here reproduces that stage with nothing else.
        const PASSES: &str = "always-inline,function(mem2reg,sccp),\
                              rewrite-statepoints-for-gc,function(instcombine)";
        let target = crate::codegen::default_target_triple();
        let rewritten = crate::inprocess::statepoint_rewritten_ir_with_passes(
            &lowered,
            &target,
            "reroot_9499",
            PASSES,
        )
        .expect("fixture survives the rewrite pipeline");

        let relocates: Vec<&str> = rewritten
            .lines()
            .filter(|line| line.contains("@llvm.experimental.gc.relocate"))
            .filter_map(|line| line.trim().split_once(" = "))
            .map(|(name, _)| name.trim())
            .collect();
        assert!(
            !relocates.is_empty(),
            "the fixture must relocate something, or this assertion has no \
             subject:\n{rewritten}"
        );

        let live_bundles: Vec<&str> = rewritten
            .lines()
            .filter(|line| line.contains("\"gc-live\""))
            .collect();
        // TWO, not three: the middle safepoint carries no `gc-live` bundle at
        // all, because the value is genuinely dead there — it is sitting in the
        // plain alloca. That hole is the whole point of the fixture.
        assert!(
            live_bundles.len() >= 2,
            "the fixture must root the value across two separate safepoints:\n{rewritten}"
        );
        let last = live_bundles.last().copied().expect("just checked");
        let live = last
            .split_once("\"gc-live\"(")
            .map(|(_, tail)| tail.split(')').next().unwrap_or(tail))
            .unwrap_or("");
        for name in &relocates {
            assert!(
                !live
                    .split(|c: char| !(c.is_alphanumeric() || matches!(c, '%' | '_' | '.')))
                    .any(|tok| tok == *name),
                "#9499: the last safepoint's gc-live operand is {name}, the \
                 relocate an EARLIER safepoint produced. That value is not \
                 live in between (it sits in a plain alloca), so LLVM's \
                 statepoint spill-slot reuse re-reads a slot that has been \
                 recycled. gc-live was: {live}\n{rewritten}"
            );
        }
    }

    #[test]
    fn one_logical_slot_can_root_disjoint_physical_allocas() {
        let ir = r#"define void @f() {
  %a = alloca i64
  %b = alloca double
  call void @js_shadow_slot_bind(i32 0, ptr %a)
  call void @may_collect()
  call void @js_shadow_slot_bind(i32 0, ptr %b)
  call void @may_collect()
  ret void
}
"#;

        let lowered =
            lower_precise_roots_to_native_stack(crate::gc_call_effects::test_effects(), ir, "f", 1);
        assert!(lowered.contains("%a = alloca ptr addrspace(1)"));
        assert!(lowered.contains("%b = alloca ptr addrspace(1)"));
        assert!(!lowered.contains("@js_shadow_slot_bind"));
    }
}

/// Give every catch-all landing pad whose value nothing reads the `token`
/// type RS4GC wants. A pad that is read keeps its type: retyping it would
/// break the reader silently.
pub(super) fn retype_landing_pads_for_statepoints(body: &mut Body) {
    if !body.lines().iter().any(|line| line.op == Op::CatchAllPad) {
        return;
    }
    // One pass over the whole function for the mention census; a pad is read
    // when its name is mentioned anywhere but in its own definition.
    let mentions = count_mentions(body);
    body.rewrite(|out, _, line| match line.result {
        Some(pad) if line.op == Op::CatchAllPad && mentions[pad.index()] == 1 => {
            let text = format!("%{} = landingpad token cleanup\n", out.body().name(pad));
            out.push(&text);
        }
        _ => out.keep(line),
    });
}

/// How many times the body mentions each local.
fn count_mentions(body: &Body) -> Vec<u32> {
    let mut mentions = vec![0u32; body.name_count()];
    for line in body.lines() {
        for mention in body.mentions(line) {
            mentions[mention.name.index()] += 1;
        }
    }
    mentions
}

#[cfg(test)]
mod stack_map_tests {
    fn retype_landing_pads_for_statepoints(ir: &str) -> String {
        let mut body = super::Body::parse(ir.to_string());
        super::retype_landing_pads_for_statepoints(&mut body);
        body.into_text()
    }

    #[test]
    fn retypes_dead_landing_pads_for_rs4gc() {
        let ir = "define void @probe() {\n\
                  entry:\n\
                  %lp = landingpad { ptr, i32 } catch ptr null\n\
                  br label %next\n\
                  }\n";
        let out = retype_landing_pads_for_statepoints(ir);
        assert!(out.contains("%lp = landingpad token cleanup"), "{out}");
    }

    #[test]
    fn leaves_a_used_landing_pad_alone() {
        // If the pad's payload is read, retyping it to `token` would break the
        // consumer silently. Fail closed: RS4GC's loud verifier error is the
        // better outcome.
        let ir = "define void @probe() {\n\
                  entry:\n\
                  %lp = landingpad { ptr, i32 } catch ptr null\n\
                  %exn = extractvalue { ptr, i32 } %lp, 0\n\
                  br label %next\n\
                  }\n";
        let out = retype_landing_pads_for_statepoints(ir);
        assert!(
            out.contains("%lp = landingpad { ptr, i32 } catch ptr null"),
            "{out}"
        );
    }
}

#[cfg(test)]
mod equivalence_tests;

#[cfg(test)]
mod root_launder_budget_tests;
