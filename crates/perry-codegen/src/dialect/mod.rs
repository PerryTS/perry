//! Reader for Perry's LLVM-IR dialect: consumes one finalized function's
//! text (`LlFunction::to_ir()` output) and constructs it natively in an
//! inkwell module. See `native_emit.rs` for where this sits in Phase 2.
//!
//! This is NOT a general LLVM parser — it accepts the closed set of
//! instruction, type, and operand forms perry-codegen emits (bounded by the
//! corpus census in the experiment doc) and errors on anything else, so a
//! new emission form fails loudly at construction instead of silently
//! diverging. The LLVM verifier and `PERRY_LLVM_INPROCESS=diff` are the
//! nets behind it.
//!
//! Instructions keep their textual `%names`, so a natively-built function
//! prints comparably to the text-parsed arm in diff mode.

use std::collections::HashMap;

use anyhow::{anyhow, bail, Context as AnyhowContext, Result};
use inkwell::basic_block::BasicBlock;
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::types::{AsTypeRef, BasicTypeEnum};
use inkwell::values::{
    AsValueRef, BasicMetadataValueEnum, BasicValue, BasicValueEnum, FunctionValue,
    InstructionValue, PhiValue, PointerValue,
};
use inkwell::{AddressSpace, FloatPredicate, IntPredicate};

mod atomic;
mod branch_meta;
mod eh;
#[cfg(test)]
mod from_text;
pub(crate) mod numbered;
mod text;
mod types;
mod vector;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use from_text::{add_function_from_text, add_function_from_text_with};

/// LLVM's numeric id for the `preserve_none` calling convention
/// (`llvm::CallingConv::PreserveNone`, llvm/IR/CallingConv.h — 21 in the
/// pinned LLVM 22 line). Must name the same convention as the textual token
/// `crate::inst::PRESERVE_NONE_CC`; a define/call-site pair that disagrees
/// is UB, so both the function value and every call/invoke site set this
/// explicitly when the token is present.
pub(crate) const LLVM_CC_PRESERVE_NONE: u32 = 21;
/// LLVM PreserveMost: shared births save live caller registers in one body.
pub(crate) const LLVM_CC_PRESERVE_MOST: u32 = 14;

pub(crate) use numbered::NumberedMetadata;
use text::{
    add_enum_attr, apply_flags, attach_trailing_metadata, be, float_pred, inline_metadata,
    int_pred, rauw, rmatch_paren, set_alignment_if_any, set_invariant_load, split_top_level,
    take_quoted, unquote,
};
use types::{basic_type, constant, fn_type_of, indirect_fn_type, strip_label, ty_and_val};
#[cfg(test)]
pub(crate) mod tests;

/// Create (only) the function declaration for `fn_text`'s define header, so
/// later-defined functions are callable while earlier bodies are read. The
/// native path pre-declares every define before reading any body — calls to
/// module-internal functions are forward references at module scope, exactly
/// like registers are at function scope.
#[cfg(test)] // retained as the text-path oracle for native-emission debugging
pub(crate) fn predeclare_function_from_text<'ctx>(
    context: &'ctx Context,
    module: &Module<'ctx>,
    fn_text: &str,
) -> Result<()> {
    let header = fn_text
        .lines()
        .next()
        .ok_or_else(|| anyhow!("empty function text"))?;
    FnReader::declare_from_header(context, module, header)?;
    Ok(())
}

/// Streaming construction: begin from a define header, feed finalized body
/// lines one at a time (the `LlFunction::for_each_final_line` seam — no
/// per-function text materialization), then `finish`.
pub(crate) struct FnStream<'ctx, 'm> {
    inner: FnReader<'ctx, 'm>,
}

impl<'ctx, 'm> FnStream<'ctx, 'm> {
    /// `metadata` holds the module's numbered metadata (the same lines the
    /// skeleton text defines); `!N` references resolve against it.
    pub(crate) fn begin(
        context: &'ctx Context,
        module: &'m Module<'ctx>,
        metadata: &'m NumberedMetadata<'ctx>,
        header: &str,
    ) -> Result<Self> {
        Ok(Self {
            inner: FnReader::begin(context, module, metadata, header)?,
        })
    }

    pub(crate) fn line(&mut self, line: &str) -> Result<()> {
        let t = line.trim();
        if t.is_empty() || t.starts_with(';') || t == "}" {
            return Ok(());
        }
        if let Some(label) = t.strip_suffix(':') {
            // Block label lines are never indented instructions.
            if !line.starts_with(' ') {
                return self.inner.enter_block(label);
            }
        }
        self.inner
            .instruction(t)
            .with_context(|| format!("in line: {t}"))
    }

    /// Consume one finalized item — the native fast path. Typed
    /// instructions construct directly; only labels, splices, and `Raw`
    /// payloads go through the line reader.
    pub(crate) fn item(&mut self, item: &crate::function::FinalItem<'_>) -> Result<()> {
        use crate::function::FinalItem as FI;
        match item {
            FI::Label(l) => self.inner.enter_block(l),
            FI::Blank => Ok(()),
            FI::Text(t) => self.line(t),
            FI::Inst(crate::inst::LlInst::Raw(s)) => self.line(s),
            FI::Inst(i) => self.inner.typed(i),
        }
    }

    /// Returns `(typed, raw)` instruction counts — the migration ratchet.
    pub(crate) fn finish(self) -> Result<(usize, usize)> {
        self.inner.finish()
    }
}

struct FnReader<'ctx, 'm> {
    ctx: &'ctx Context,
    module: &'m Module<'ctx>,
    /// The module's numbered metadata (`!N` attachments and loop IDs).
    metadata: &'m NumberedMetadata<'ctx>,
    builder: Builder<'ctx>,
    func: FunctionValue<'ctx>,
    /// label -> basic block (created lazily on first reference).
    blocks: HashMap<String, BasicBlock<'ctx>>,
    /// `%name` -> value.
    vals: HashMap<String, BasicValueEnum<'ctx>>,
    /// Phi incomings deferred until every register is defined
    /// (loop-carried values are forward references at phi-build time).
    pending_phis: Vec<(PhiValue<'ctx>, BasicTypeEnum<'ctx>, Vec<(String, String)>)>,
    /// Non-phi forward references (measured in the corpus: the megamorphic
    /// `idispatch.tower` shape uses a register before its defining block
    /// appears in the text). Each unresolved `%reg` use gets a placeholder
    /// that is RAUW'd and erased when the real definition arrives — the
    /// same strategy LLVM's own `.ll` parser uses.
    ///
    /// The placeholder is a `load` from a scratch `alloca` — real
    /// instructions the builder can never constant-fold. The first version
    /// used `select true, undef, undef`, which the C-API builder folds to
    /// the uniqued constant `undef`: un-RAUW-able, verifier-clean, and it
    /// silently turned every non-phi forward reference into `undef` (caught
    /// as the class-family miscompile: `(number).set is not a function`).
    placeholders: HashMap<String, (BasicValueEnum<'ctx>, inkwell::values::PointerValue<'ctx>)>,
    /// Most recently *entered* (label line) block, used to keep the
    /// function's block order equal to textual order even when a forward
    /// branch created the block object earlier.
    last_entered: Option<BasicBlock<'ctx>>,
    positioned: bool,
    raw_count: usize,
    typed_count: usize,
}

/// Pieces of a `define [linkage] RET @NAME(T %p, ...) [attrs] {` line.
struct ParsedHeader {
    linkage: Option<Linkage>,
    ret_tok: String,
    name: String,
    /// (type token, `%name`) per parameter.
    params: Vec<(String, String)>,
    attr_str: String,
    /// `section "NAME"`: the JS text section on x86_64 Linux.
    section: Option<String>,
    /// `personality ptr @NAME` clause, if the define carries one (#7302:
    /// every function containing try/catch does).
    personality: Option<String>,
    /// `gc "statepoint-example"` — the GC strategy name (#7982). This is not
    /// decoration: it is what makes RS4GC rewrite the function's
    /// `addrspace(1)` values into statepoint sequences, so dropping it would
    /// build a module that verifies, runs, and has no precise roots. The
    /// native path must reproduce it or it is not building the same program.
    gc_strategy: Option<String>,
    /// `preserve_nonecc` between linkage and return type (#8175). Applied as
    /// the function's calling convention; every call site carries it too.
    preserve_none: bool,
    preserve_most: bool,
}

/// The section clause and the remaining attribute text of a define line
/// (unit tests of the header renderer).
#[cfg(test)]
pub(crate) fn parse_header_for_tests(header: &str) -> Result<(Option<String>, String)> {
    let h = parse_header(header)?;
    Ok((h.section, h.attr_str))
}

fn parse_header(header: &str) -> Result<ParsedHeader> {
    let rest = header
        .strip_prefix("define ")
        .ok_or_else(|| anyhow!("not a define line: {header}"))?;
    let rest = rest
        .strip_suffix('{')
        .ok_or_else(|| anyhow!("define line missing open brace"))?
        .trim_end();

    // Linkage, calling convention and return type stand before the name.
    // The return type is all of the text left there: a type can hold
    // spaces (`<2 x i64>`, the pair a view hold's refresh helper returns;
    // `ptr addrspace(1)`), so it is not one whitespace token.
    let at = rest
        .find('@')
        .ok_or_else(|| anyhow!("define line missing @name"))?;
    let mut head = rest[..at].trim();
    let mut word = |w: &str| match head.strip_prefix(w) {
        Some(tail) if tail.is_empty() || tail.starts_with(char::is_whitespace) => {
            head = tail.trim_start();
            true
        }
        _ => false,
    };
    let linkage = if word("internal") {
        Some(Linkage::Internal)
    } else if word("private") {
        Some(Linkage::Private)
    } else if word("linkonce_odr") {
        Some(Linkage::LinkOnceODR)
    } else if word("weak_odr") {
        Some(Linkage::WeakODR)
    } else if word("available_externally") {
        Some(Linkage::AvailableExternally)
    } else {
        // Explicit default linkage (init_body functions carry it).
        word("external");
        None
    };
    let preserve_none = word(crate::inst::PRESERVE_NONE_CC);
    let preserve_most = word("preserve_mostcc");
    if head.is_empty() {
        bail!("define line missing return type");
    }
    let ret_tok = head.to_string();

    let after = &rest[at + 1..];
    let paren = after
        .find('(')
        .ok_or_else(|| anyhow!("define line missing param list"))?;
    let name = unquote(&after[..paren]);
    let close = rmatch_paren(after, paren)?;
    let params_str = &after[paren + 1..close];
    let mut attr_str = after[close + 1..].trim().to_string();
    // `personality ptr @NAME` sits with the fn attributes on the define
    // line; lift it out so the attribute loop only sees real attributes.
    let mut personality = None;
    if let Some(pos) = attr_str.find("personality ") {
        let tail = attr_str[pos..].to_string();
        attr_str = attr_str[..pos].trim_end().to_string();
        let pname = tail
            .trim_start_matches("personality ")
            .trim()
            .trim_start_matches("ptr ")
            .trim()
            .trim_start_matches('@')
            .trim();
        if pname.is_empty() {
            bail!("malformed personality clause: {tail}");
        }
        personality = Some(unquote(pname));
    }

    // `gc "statepoint-example"` — same treatment as `personality`, and for the
    // same reason: it carries a space, so the whitespace-split attribute loop
    // below would see `gc` and `"statepoint-example"` as two junk attributes.
    let mut gc_strategy = None;
    if let Some(pos) = attr_str.find("gc \"") {
        let tail = attr_str[pos..].to_string();
        attr_str = attr_str[..pos].trim_end().to_string();
        let name = tail
            .trim_start_matches("gc ")
            .trim()
            .trim_matches('"')
            .to_string();
        if name.is_empty() {
            bail!("malformed gc strategy clause: {tail}");
        }
        gc_strategy = Some(name);
    }

    // `section "NAME"` precedes `gc` on the define line (x86_64 Linux puts
    // every generated function in the JS text section): lifted out as the
    // clauses above are, since the attribute loop would read it as junk.
    let mut section = None;
    if let Some(pos) = attr_str.find("section \"") {
        let tail = attr_str[pos..].to_string();
        attr_str = attr_str[..pos].trim_end().to_string();
        let name = tail
            .trim_start_matches("section ")
            .trim()
            .trim_matches('"')
            .to_string();
        if name.is_empty() {
            bail!("malformed section clause: {tail}");
        }
        section = Some(name);
    }

    let mut params = Vec::new();
    for p in split_top_level(params_str) {
        let p = p.trim();
        if p.is_empty() {
            continue;
        }
        let (ty_tok, name_tok) = p
            .rsplit_once(' ')
            .ok_or_else(|| anyhow!("bad param: {p}"))?;
        params.push((ty_tok.trim().to_string(), name_tok.trim().to_string()));
    }
    Ok(ParsedHeader {
        linkage,
        ret_tok,
        name,
        params,
        attr_str,
        section,
        personality,
        gc_strategy,
        preserve_none,
        preserve_most,
    })
}

impl<'ctx, 'm> FnReader<'ctx, 'm> {
    /// Find-or-create the function for a define header, with its real
    /// signature and linkage. Idempotent: pre-declaration and body reading
    /// both land here.
    fn declare_from_header(
        ctx: &'ctx Context,
        module: &Module<'ctx>,
        header: &str,
    ) -> Result<FunctionValue<'ctx>> {
        let h = parse_header(header)?;
        let mut mtypes: Vec<inkwell::types::BasicMetadataTypeEnum> = Vec::new();
        for (ty_tok, _) in &h.params {
            mtypes.push(basic_type(ctx, ty_tok)?.into());
        }
        let fn_type = fn_type_of(ctx, &h.ret_tok, &mtypes)?;
        let func = match module.get_function(&h.name) {
            Some(f) => f,
            None => module.add_function(&h.name, fn_type, None),
        };
        if let Some(l) = h.linkage {
            func.set_linkage(l);
        }
        if h.preserve_most {
            func.set_call_conventions(LLVM_CC_PRESERVE_MOST);
        }
        if h.preserve_none {
            func.set_call_conventions(LLVM_CC_PRESERVE_NONE);
        }
        Ok(func)
    }

    fn begin(
        ctx: &'ctx Context,
        module: &'m Module<'ctx>,
        metadata: &'m NumberedMetadata<'ctx>,
        header: &str,
    ) -> Result<Self> {
        let h = parse_header(header)?;
        let func = Self::declare_from_header(ctx, module, header)?;
        // The skeleton predeclares defined names so globals can refer to
        // them; a body on the function here still means a duplicate define.
        if func.count_basic_blocks() > 0 {
            bail!("duplicate define of @{}", h.name);
        }
        let param_names: Vec<String> = h.params.iter().map(|(_, n)| n.clone()).collect();
        if let Some(pname) = &h.personality {
            let pf = module
                .get_function(pname)
                .ok_or_else(|| anyhow!("personality @{pname} not declared"))?;
            func.set_personality_function(pf);
        }
        // The GC strategy drives RS4GC, which is the whole reason
        // `addrspace(1)` appears in this IR; a native module that dropped it
        // would verify, run, and quietly have no precise roots (#7982).
        if let Some(strategy) = &h.gc_strategy {
            func.set_gc(strategy);
        }
        if let Some(section) = &h.section {
            func.set_section(Some(section));
        }
        let attr_str = h.attr_str;
        for a in attr_str.split_whitespace() {
            match a {
                // Perry stamps no attribute-group ref on any define (#7302). The losing mode stops
                // compiling rather than lingering as an untested branch (kill policy), so a corpus still
                // carrying a setjmp-era group (#0 returns_twice, #1 noinline) is stale and must say so
                // loudly.
                "alwaysinline" | "inlinehint" | "noinline" | "optsize" | "minsize" => {
                    add_enum_attr(ctx, func, a)
                }
                // String attributes: `"frame-pointer"="non-leaf"`, and the
                // valueless `"key"` form LLVM also accepts.
                other if other.starts_with('"') => {
                    let (k, v) = match other.split_once("\"=\"") {
                        Some((k, v)) => (k.trim_matches('"'), v.trim_matches('"')),
                        None => (other.trim_matches('"'), ""),
                    };
                    if k.is_empty() {
                        bail!("malformed string attribute `{other}`");
                    }
                    func.add_attribute(
                        inkwell::attributes::AttributeLoc::Function,
                        ctx.create_string_attribute(k, v),
                    );
                }
                other => bail!("unknown define attribute `{other}`"),
            }
        }
        for (i, pname) in param_names.iter().enumerate() {
            let pv = func
                .get_nth_param(i as u32)
                .ok_or_else(|| anyhow!("param {i} missing"))?;
            pv.set_name(pname.trim_start_matches('%'));
            // Params are registered under their `%name`.
        }

        let builder = ctx.create_builder();
        let mut vals = HashMap::new();
        for (i, pname) in param_names.iter().enumerate() {
            vals.insert(pname.clone(), func.get_nth_param(i as u32).unwrap());
        }
        Ok(Self {
            ctx,
            module,
            metadata,
            builder,
            func,
            blocks: HashMap::new(),
            vals,
            pending_phis: Vec::new(),
            placeholders: HashMap::new(),
            last_entered: None,
            positioned: false,
            raw_count: 0,
            typed_count: 0,
        })
    }

    fn block(&mut self, label: &str) -> BasicBlock<'ctx> {
        if let Some(b) = self.blocks.get(label) {
            return *b;
        }
        let b = self.ctx.append_basic_block(self.func, label);
        self.blocks.insert(label.to_string(), b);
        b
    }

    fn enter_block(&mut self, label: &str) -> Result<()> {
        let b = self.block(label);
        if let Some(prev) = self.last_entered {
            // A forward branch may have created this block before blocks
            // that textually precede it; re-anchor to textual order (block
            // order is semantically free but affects layout and makes the
            // diff harness exact).
            let _ = b.move_after(prev);
        }
        self.last_entered = Some(b);
        self.builder.position_at_end(b);
        self.positioned = true;
        Ok(())
    }

    fn def(&mut self, name: &str, v: BasicValueEnum<'ctx>) -> Result<()> {
        if let Some((ph, scratch)) = self.placeholders.remove(name) {
            rauw(name, ph, v)?;
            if let Some(inst) = ph.as_instruction_value() {
                let _ = inst.erase_from_basic_block();
            }
            if let Some(inst) = scratch.as_instruction_value() {
                let _ = inst.erase_from_basic_block();
            }
        }
        self.vals.insert(name.to_string(), v);
        Ok(())
    }

    /// Resolve `(type, token)` to a value. An undefined `%reg` becomes a
    /// typed placeholder resolved by a later `def` (see `placeholders`).
    fn val(&mut self, ty: BasicTypeEnum<'ctx>, tok: &str) -> Result<BasicValueEnum<'ctx>> {
        let tok = tok.trim();
        if let Some(v) = self.vals.get(tok) {
            return Ok(*v);
        }
        if tok.starts_with('%') {
            // Non-foldable placeholder: load from a scratch alloca. Both
            // instructions are erased when the definition arrives.
            let reg = tok.trim_start_matches('%');
            let scratch = self
                .builder
                .build_alloca(ty, &format!("fwdslot.{reg}"))
                .map_err(be)?;
            let ph = self
                .builder
                .build_load(ty, scratch, &format!("fwd.{reg}"))
                .map_err(be)?;
            debug_assert!(
                ph.as_instruction_value().is_some(),
                "placeholder must be a real instruction"
            );
            self.placeholders.insert(tok.to_string(), (ph, scratch));
            self.vals.insert(tok.to_string(), ph);
            return Ok(ph);
        }
        constant(self.ctx, self.module, ty, tok)
    }

    fn instruction(&mut self, t: &str) -> Result<()> {
        if !self.positioned {
            bail!("instruction before first block label");
        }
        self.raw_count += 1;
        // `%r = op ...` vs bare op.
        if let Some((lhs, rhs)) = t.split_once(" = ") {
            let (op, rest) = rhs
                .split_once(' ')
                .ok_or_else(|| anyhow!("malformed instruction"))?;
            self.value_inst(lhs.trim(), op, rest.trim())
        } else {
            let (op, rest) = t.split_once(' ').unwrap_or((t, ""));
            self.bare_inst(op, rest.trim())
        }
    }

    fn freeze(&mut self, dst: &str, av: BasicValueEnum<'ctx>) -> Result<BasicValueEnum<'ctx>> {
        let name = std::ffi::CString::new(dst.trim_start_matches('%'))?;
        // SAFETY: the builder is positioned in this function's block and `av`
        // is a value of the same context.
        let raw = unsafe {
            llvm_sys::core::LLVMBuildFreeze(
                self.builder.as_mut_ptr(),
                inkwell::values::AsValueRef::as_value_ref(&av),
                name.as_ptr(),
            )
        };
        // SAFETY: freeze returns a first-class value of `av`'s type.
        Ok(unsafe { BasicValueEnum::new(raw) })
    }

    fn value_inst(&mut self, dst: &str, op: &str, rest: &str) -> Result<()> {
        let v: BasicValueEnum = match op {
            "alloca" => {
                // `alloca T[, align N][, !kind !node]...`
                let parts = split_top_level(rest);
                let ty = basic_type(self.ctx, parts.first().map_or(rest, String::as_str))?;
                let p = self
                    .builder
                    .build_alloca(ty, dst.trim_start_matches('%'))
                    .map_err(be)?;
                let meta = parts
                    .iter()
                    .position(|part| part.starts_with('!'))
                    .unwrap_or(parts.len());
                set_alignment_if_any(p.as_instruction_value(), &parts[..meta].join(", "));
                attach_trailing_metadata(
                    self.ctx,
                    self.metadata,
                    p.as_instruction_value(),
                    &parts[meta..],
                )?;
                p.into()
            }
            "load" => {
                let mut rest2 = rest;
                let mut volatile = false;
                let mut atomic = false;
                loop {
                    if let Some(r) = rest2.strip_prefix("volatile ") {
                        volatile = true;
                        rest2 = r;
                    } else if let Some(r) = rest2.strip_prefix("atomic ") {
                        atomic = true;
                        rest2 = r;
                    } else {
                        break;
                    }
                }
                self.load(dst, volatile, atomic, rest2)?
            }
            "fneg" => {
                let (ty_tok, vtok) = ty_and_val(rest)?;
                let v = self.val(basic_type(self.ctx, ty_tok)?, vtok)?;
                self.builder
                    .build_float_neg(v.into_float_value(), dst.trim_start_matches('%'))
                    .map_err(be)?
                    .into()
            }
            // `freeze T V`: a rendered (text) line reaches here too, so it
            // must not fall through to the binary-op arm.
            "freeze" => {
                let (ty_tok, vtok) = ty_and_val(rest)?;
                let v = self.val(basic_type(self.ctx, ty_tok)?, vtok)?;
                self.freeze(dst, v)?
            }
            "phi" => return self.phi(dst, rest),
            "call" | "tail call" => self
                .call(Some(dst), rest)?
                .ok_or_else(|| anyhow!("call with result had void type"))?,
            "invoke" => return self.invoke(Some(dst), rest).map(|_| ()),
            "landingpad" => return self.landingpad(dst, rest),
            "getelementptr" => self.gep(dst, rest)?,
            "select" => {
                // `select i1 C, T A, T B`
                let parts = split_top_level(rest);
                if parts.len() != 3 {
                    bail!("bad select");
                }
                let (cty, ctok) = ty_and_val(&parts[0])?;
                let cond = self.val(basic_type(self.ctx, cty)?, ctok)?;
                let (aty, atok) = ty_and_val(&parts[1])?;
                let ty = basic_type(self.ctx, aty)?;
                let a = self.val(ty, atok)?;
                let (_bty, btok) = ty_and_val(&parts[2])?;
                let bv = self.val(ty, btok)?;
                self.builder
                    .build_select(cond.into_int_value(), a, bv, dst.trim_start_matches('%'))
                    .map_err(be)?
            }
            // Vector forms (#8228). These MUST be dispatched by name: the
            // fallthrough below is the binary-op arm, which sees a
            // three-operand `insertelement` as a malformed `add` and reports
            // "bad binary op `insertelement` operands" — the failure that
            // blocked every multi-unit module once #8204 started emitting the
            // header-image compose.
            "insertelement" => self.insert_element(dst, rest)?,
            "extractelement" => self.extract_element(dst, rest)?,
            "shufflevector" => self.shuffle_vector(dst, rest)?,
            "atomicrmw" => self.atomic_rmw(rest)?,
            "cmpxchg" => self.cmpxchg(rest)?,
            "extractvalue" => self.extract_value(dst, rest)?,
            _ => self.binary_or_cast(dst, op, rest)?,
        };
        self.def(dst, v)?;
        Ok(())
    }

    fn bare_inst(&mut self, op: &str, rest: &str) -> Result<()> {
        match op {
            "store" => {
                if let Some(rest) = rest.strip_prefix("atomic ") {
                    return self.atomic_store(rest);
                }
                let volatile = rest.starts_with("volatile ");
                let rest = rest.strip_prefix("volatile ").unwrap_or(rest);
                // `store T V, ptr P[, align N]`
                let parts = split_top_level(rest);
                if parts.len() < 2 {
                    bail!("bad store");
                }
                let (vty, vtok) = ty_and_val(&parts[0])?;
                let ty = basic_type(self.ctx, vty)?;
                let v = self.val(ty, vtok)?;
                let (pty, ptok) = ty_and_val(&parts[1])?;
                let p = self.val(basic_type(self.ctx, pty)?, ptok)?;
                let inst = self
                    .builder
                    .build_store(p.into_pointer_value(), v)
                    .map_err(be)?;
                if volatile {
                    let _ = inst.set_volatile(true);
                }
                set_alignment_if_any(Some(inst), rest);
                attach_trailing_metadata(self.ctx, self.metadata, Some(inst), &parts[2..])?;
                Ok(())
            }
            "br" => {
                // `br label %A[, !k !N]` / `br i1 C, label %A, label %B[, !k !N]`:
                // a loop latch carries its `!llvm.loop` ID, an admission its
                // version mark.
                let parts = split_top_level(rest);
                let (inst, meta) = if parts[0].starts_with("label ") {
                    let b = self.block(strip_label(&parts[0])?);
                    let inst = self.builder.build_unconditional_branch(b).map_err(be)?;
                    (inst, &parts[1..])
                } else {
                    if parts.len() < 3 {
                        bail!("bad conditional br");
                    }
                    let (cty, ctok) = ty_and_val(&parts[0])?;
                    let c = self.val(basic_type(self.ctx, cty)?, ctok)?;
                    let a = self.block(strip_label(&parts[1])?);
                    let b = self.block(strip_label(&parts[2])?);
                    let inst = self
                        .builder
                        .build_conditional_branch(c.into_int_value(), a, b)
                        .map_err(be)?;
                    (inst, &parts[3..])
                };
                if meta.iter().any(|p| !p.trim_start().starts_with('!')) {
                    bail!("bad br operands `{rest}`");
                }
                attach_trailing_metadata(self.ctx, self.metadata, Some(inst), meta)?;
                Ok(())
            }
            "ret" => {
                if rest == "void" {
                    self.builder.build_return(None).map_err(be)?;
                } else {
                    let (ty_tok, vtok) = ty_and_val(rest)?;
                    let ty = basic_type(self.ctx, ty_tok)?;
                    let v = self.val(ty, vtok)?;
                    self.builder.build_return(Some(&v)).map_err(be)?;
                }
                Ok(())
            }
            "call" | "tail call" => self.call(None, rest).map(|_| ()),
            "invoke" => self.invoke(None, rest).map(|_| ()),
            "switch" => self.switch(rest),
            "unreachable" => {
                self.builder.build_unreachable().map_err(be)?;
                Ok(())
            }
            other => bail!("unknown instruction `{other}`"),
        }
    }

    fn load(
        &mut self,
        dst: &str,
        volatile: bool,
        atomic: bool,
        rest: &str,
    ) -> Result<BasicValueEnum<'ctx>> {
        // `T, ptr P[ <ordering>][, align N]`
        let parts = split_top_level(rest);
        if parts.len() < 2 {
            bail!("bad load");
        }
        let ty = basic_type(self.ctx, parts[0].trim())?;
        let (pty, pval) = ty_and_val(&parts[1])?;
        // An atomic load's ordering keyword trails the pointer operand
        // (`ptr @g seq_cst`), measured in the corpus census. The pointer
        // itself can contain spaces: a constant expression such as the
        // Windows TEB read `inttoptr (i64 88 to ptr addrspace(256))`.
        let (ptok, ordering) = match pval.rsplit_once(char::is_whitespace) {
            Some((pointer, ordering)) if atomic && !pointer.trim().is_empty() => {
                (pointer.trim(), Some(ordering))
            }
            _ => (pval, None),
        };
        if ptok.is_empty() {
            bail!("bad load pointer");
        }
        let p = self.val(basic_type(self.ctx, pty)?, ptok)?;
        let v = self
            .builder
            .build_load(ty, p.into_pointer_value(), dst.trim_start_matches('%'))
            .map_err(be)?;
        if volatile {
            let _ = v.as_instruction_value().map(|i| i.set_volatile(true));
        }
        attach_trailing_metadata(
            self.ctx,
            self.metadata,
            v.as_instruction_value(),
            &parts[2..],
        )?;
        if atomic {
            let ord = match ordering {
                Some("seq_cst") => {
                    llvm_sys::LLVMAtomicOrdering::LLVMAtomicOrderingSequentiallyConsistent
                }
                Some("acquire") => llvm_sys::LLVMAtomicOrdering::LLVMAtomicOrderingAcquire,
                Some("monotonic") => llvm_sys::LLVMAtomicOrdering::LLVMAtomicOrderingMonotonic,
                Some("unordered") => llvm_sys::LLVMAtomicOrdering::LLVMAtomicOrderingUnordered,
                other => bail!("unsupported atomic ordering {other:?}"),
            };
            if let Some(inst) = v.as_instruction_value() {
                unsafe { llvm_sys::core::LLVMSetOrdering(inst.as_value_ref(), ord) };
            }
        }
        set_alignment_if_any(v.as_instruction_value(), rest);
        Ok(v)
    }

    fn phi(&mut self, dst: &str, rest: &str) -> Result<()> {
        // `T [ V, %B ], [ V2, %B2 ], ...`
        let (ty_tok, incs) = rest.split_once('[').ok_or_else(|| anyhow!("bad phi"))?;
        let ty = basic_type(self.ctx, ty_tok.trim())?;
        let phi = self
            .builder
            .build_phi(ty, dst.trim_start_matches('%'))
            .map_err(be)?;
        let mut pending = Vec::new();
        for pair in format!("[{incs}").split(']') {
            let pair = pair.trim().trim_start_matches(',').trim();
            let Some(body) = pair.strip_prefix('[') else {
                continue;
            };
            let (v, b) = body
                .split_once(',')
                .ok_or_else(|| anyhow!("bad phi incoming: {body}"))?;
            pending.push((
                v.trim().to_string(),
                b.trim().trim_start_matches('%').to_string(),
            ));
        }
        self.def(dst, phi.as_basic_value())?;
        self.pending_phis.push((phi, ty, pending));
        Ok(())
    }

    fn gep(&mut self, dst: &str, rest: &str) -> Result<BasicValueEnum<'ctx>> {
        let mut flags = 0;
        let mut rest = rest;
        while let Some((word, tail)) = rest.split_once(' ') {
            flags |= match word {
                "inbounds" => llvm_sys::LLVMGEPFlagInBounds,
                "nusw" => llvm_sys::LLVMGEPFlagNUSW,
                "nuw" => llvm_sys::LLVMGEPFlagNUW,
                _ => break,
            };
            rest = tail;
        }
        let parts = split_top_level(rest);
        if parts.len() < 2 {
            bail!("bad getelementptr");
        }
        let pointee = basic_type(self.ctx, parts[0].trim())?;
        let (_pty, ptok) = ty_and_val(&parts[1])?;
        let p = self
            .val(self.ctx.ptr_type(AddressSpace::default()).into(), ptok)?
            .into_pointer_value();
        let mut idx = Vec::new();
        for part in &parts[2..] {
            let (ity, itok) = ty_and_val(part)?;
            idx.push(self.val(basic_type(self.ctx, ity)?, itok)?.into_int_value());
        }
        let name = std::ffi::CString::new(dst.trim_start_matches('%'))?;
        let mut idx: Vec<_> = idx.iter().map(|v| v.as_value_ref()).collect();
        // SAFETY: the builder is positioned in this function's block, and the
        // operands are values and types of the same context. (inkwell has no
        // builder with these flags.)
        let v = unsafe {
            PointerValue::new(llvm_sys::core::LLVMBuildGEPWithNoWrapFlags(
                self.builder.as_mut_ptr(),
                pointee.as_type_ref(),
                p.as_value_ref(),
                idx.as_mut_ptr(),
                idx.len() as u32,
                name.as_ptr(),
                flags,
            ))
        };
        Ok(v.into())
    }

    fn switch(&mut self, rest: &str) -> Result<()> {
        // `switch T V, label %DEF [ T C1, label %B1 T C2, label %B2 ... ]`
        // (zero occurrences in the corpus census; kept because the semantic
        // surface can emit it and losing it would fail loudly anyway).
        let (head, cases) = rest.split_once('[').ok_or_else(|| anyhow!("bad switch"))?;
        let head_parts = split_top_level(head.trim());
        if head_parts.len() != 2 {
            bail!("bad switch head");
        }
        let (vty, vtok) = ty_and_val(&head_parts[0])?;
        let ty = basic_type(self.ctx, vty)?;
        let v = self.val(ty, vtok)?.into_int_value();
        let def = self.block(strip_label(&head_parts[1])?);
        // Case list: `T C, label %B` repeated, whitespace-separated.
        let mut pairs = Vec::new();
        let toks: Vec<&str> = cases
            .trim()
            .trim_end_matches(']')
            .split_whitespace()
            .collect();
        let mut i = 0;
        while i + 3 < toks.len() + 1 {
            if i + 4 > toks.len() {
                break;
            }
            let cty = toks[i];
            let ctok = toks[i + 1].trim_end_matches(',');
            if toks[i + 2] != "label" {
                bail!("bad switch case near `{}`", toks[i..].join(" "));
            }
            let bb = self.block(toks[i + 3].trim_start_matches('%'));
            let cv = self.val(basic_type(self.ctx, cty)?, ctok)?.into_int_value();
            pairs.push((cv, bb));
            i += 4;
        }
        self.builder.build_switch(v, def, &pairs).map_err(be)?;
        Ok(())
    }

    /// Calls: direct `@f(...)`, indirect `%fp(...)` (with or without a
    /// pre-opaque `(sig)*` type), and Perry-emitted inline asm.
    /// One call argument. A `metadata` operand is an inline metadata tree
    /// (`llvm.read_register`'s register name, a noalias scope declaration);
    /// every other operand is a basic value of its type.
    fn call_arg(
        &mut self,
        ty: &str,
        tok: &str,
    ) -> Result<(
        BasicMetadataValueEnum<'ctx>,
        inkwell::types::BasicMetadataTypeEnum<'ctx>,
    )> {
        if ty == "metadata" {
            let node = inline_metadata(self.ctx, tok)?;
            return Ok((node.into(), self.ctx.metadata_type().into()));
        }
        let bt = basic_type(self.ctx, ty)?;
        Ok((self.val(bt, tok)?.into(), bt.into()))
    }

    fn call(&mut self, dst: Option<&str>, rest: &str) -> Result<Option<BasicValueEnum<'ctx>>> {
        // Optional fast-math prefix tokens on float-returning calls.
        let rest = rest
            .trim_start_matches("reassoc ")
            .trim_start_matches("contract ")
            .trim_start();

        // #8175: explicit calling-convention token before the return type.
        let (rest, preserve_none) = match rest.strip_prefix(crate::inst::PRESERVE_NONE_CC) {
            Some(tail) => (tail.trim_start(), true),
            None => (rest, false),
        };

        let (rest, preserve_most) = match rest.strip_prefix("preserve_mostcc") {
            Some(tail) => (tail.trim_start(), true),
            None => (rest, false),
        };
        // Inline asm: `RET asm sideeffect "ASM", "CONSTRAINTS"(ARGS)`.
        // Validate the whole prefix as a return type before committing to
        // this branch: an ordinary quoted callee or operand may itself
        // contain the substring ` asm `.
        if let Some((ret_tok, asm_rest)) = rest.split_once(" asm ") {
            if ret_tok == "void" || basic_type(self.ctx, ret_tok).is_ok() {
                return self.call_asm(dst, ret_tok, asm_rest, preserve_none);
            }
        }

        // Return type is the first top-level token; everything from the
        // callee marker on is `CALLEE(ARGS)[ #attrs]`.
        let callee_pos = rest
            .find(['@', '%'])
            .ok_or_else(|| anyhow!("call without callee"))?;
        let sig_str = rest[..callee_pos].trim().trim_end_matches('*').trim();
        let after = &rest[callee_pos..];
        let paren = after
            .find('(')
            .ok_or_else(|| anyhow!("call missing arg list"))?;
        let callee = &after[..paren];
        let close = rmatch_paren(after, paren)?;
        let args_str = &after[paren + 1..close];
        // Trailing callsite attribute-group ref. #7302 removed the only one
        // perry ever emitted (`#0`, returns_twice on setjmp calls), so any
        // ref here now means stale input.
        let trailing_attr = after[close + 1..].trim();

        let mut args: Vec<BasicMetadataValueEnum> = Vec::new();
        let mut arg_types: Vec<inkwell::types::BasicMetadataTypeEnum> = Vec::new();
        for a in split_top_level(args_str) {
            let (aty, atok) = ty_and_val(&a)?;
            let (value, ty) = self.call_arg(aty, atok)?;
            args.push(value);
            arg_types.push(ty);
        }

        let name = dst.map(|d| d.trim_start_matches('%')).unwrap_or("");
        // The call's function type is the CALLSITE's, not the callee's
        // declared signature — under opaque pointers LLVM accepts (and Perry
        // emits) direct calls whose argument types differ from the declare
        // (measured: `js_native_call_value` declared `(double, i64, i64)`,
        // called with `(double, ptr, i64)`). Deriving the type from the
        // callsite and calling through the callee *pointer* reproduces the
        // text parser's semantics exactly; LLVM still prints it as a direct
        // call.
        let fn_ty = indirect_fn_type(self.ctx, sig_str, &arg_types)?;
        let callee_ptr = if let Some(fname) = callee.strip_prefix('@') {
            let name = unquote(fname);
            let f = match self.module.get_function(&name) {
                Some(f) => f,
                // LLVM's own .ll parser auto-declares `@llvm.*` intrinsics at
                // their first use (perry's clamp lowering emits smax/smin
                // calls with no textual declare). Mirror that — for
                // intrinsics ONLY; anything else undeclared stays a loud
                // error.
                None if name.starts_with("llvm.") => self.module.add_function(&name, fn_ty, None),
                None => bail!("call to undeclared @{name}"),
            };
            f.as_global_value().as_pointer_value()
        } else {
            self.val(self.ctx.ptr_type(AddressSpace::default()).into(), callee)?
                .into_pointer_value()
        };
        let site = self
            .builder
            .build_indirect_call(fn_ty, callee_ptr, &args, name)
            .map_err(be)?;
        if preserve_most {
            site.set_call_convention(LLVM_CC_PRESERVE_MOST);
        }
        if preserve_none {
            site.set_call_convention(LLVM_CC_PRESERVE_NONE);
        }
        // Pure numeric helpers use the same callsite effects on the text
        // and native construction paths, including in split codegen units.
        // `memory(read)`: LLVM 22's MemoryEffects holds two bits per
        // location (argument, inaccessible, errno, other and the two target
        // memories), `Ref` = 1 in each.
        const MEMORY_EFFECTS_READ: u64 = 0b0101_0101_0101;
        let mut trailing_attr = trailing_attr;
        loop {
            let (attr, rest) = trailing_attr
                .split_once(char::is_whitespace)
                .unwrap_or((trailing_attr, ""));
            let (kind, value) = match attr {
                "nounwind" | "willreturn" | "noinline" | "cold" => (attr, 0),
                "memory(none)" => ("memory", 0),
                // The view hold refresh helper (`expr/ta_hold.rs`
                // `emit_refresh`) only reads.
                "memory(read)" => ("memory", MEMORY_EFFECTS_READ),
                _ => break,
            };
            let id = inkwell::attributes::Attribute::get_named_enum_kind_id(kind);
            if id == 0 {
                bail!("LLVM has no callsite attribute `{kind}`");
            }
            site.add_attribute(
                inkwell::attributes::AttributeLoc::Function,
                self.ctx.create_enum_attribute(id, value),
            );
            trailing_attr = rest.trim_start();
        }
        match trailing_attr {
            "" => {}
            // `"gc-leaf-function"` (#7982): RS4GC reads it to decide the call
            // needs no statepoint. Dropping it would not fail the verifier —
            // it would produce a module with strictly MORE statepoints than
            // the textual path, i.e. a silent divergence the object-byte diff
            // would then have to catch. Same string-attribute grammar as the
            // define line.
            other if other.starts_with('"') => {
                let (k, v) = match other.split_once("\"=\"") {
                    Some((k, v)) => (k.trim_matches('"'), v.trim_matches('"')),
                    None => (other.trim_matches('"'), ""),
                };
                if k.is_empty() {
                    bail!("malformed callsite string attribute `{other}`");
                }
                site.add_attribute(
                    inkwell::attributes::AttributeLoc::Function,
                    self.ctx.create_string_attribute(k, v),
                );
            }
            other => bail!("unknown callsite attribute `{other}`"),
        }
        match site.try_as_basic_value() {
            inkwell::values::ValueKind::Basic(v) => Ok(Some(v)),
            _ => Ok(None),
        }
    }

    fn call_asm(
        &mut self,
        dst: Option<&str>,
        ret_tok: &str,
        rest: &str,
        preserve_none: bool,
    ) -> Result<Option<BasicValueEnum<'ctx>>> {
        let rest = rest.trim_start();
        let (sideeffect, rest) = match rest.strip_prefix("sideeffect") {
            Some(tail) if tail.starts_with(char::is_whitespace) => (true, tail.trim_start()),
            _ => (false, rest),
        };
        let (asm, rest) = take_quoted(rest, "inline-asm template")?;
        let rest = rest
            .trim_start()
            .strip_prefix(',')
            .ok_or_else(|| anyhow!("inline asm missing constraint separator"))?;
        let (constraints, rest) = take_quoted(rest, "inline-asm constraints")?;
        let args_and_attrs = rest.trim_start();
        if !args_and_attrs.starts_with('(') {
            bail!("inline asm missing argument list");
        }
        let close = rmatch_paren(args_and_attrs, 0)?;
        let args_str = &args_and_attrs[1..close];
        let trailing_attr = args_and_attrs[close + 1..].trim();

        let mut args: Vec<BasicMetadataValueEnum> = Vec::new();
        let mut arg_types: Vec<inkwell::types::BasicMetadataTypeEnum> = Vec::new();
        for arg in split_top_level(args_str) {
            let (aty, atok) = ty_and_val(&arg)?;
            let ty = basic_type(self.ctx, aty)?;
            args.push(self.val(ty, atok)?.into());
            arg_types.push(ty.into());
        }

        let fn_ty = fn_type_of(self.ctx, ret_tok, &arg_types)?;
        let ptr =
            self.ctx
                .create_inline_asm(fn_ty, asm, constraints, sideeffect, false, None, false);
        let name = dst.map(|d| d.trim_start_matches('%')).unwrap_or("");
        let site = self
            .builder
            .build_indirect_call(fn_ty, ptr, &args, name)
            .map_err(be)?;
        if preserve_none {
            site.set_call_convention(LLVM_CC_PRESERVE_NONE);
        }

        let trailing_attr = if let Some(rest) = trailing_attr.strip_prefix("readnone") {
            if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
                bail!("malformed inline-asm memory attribute `{trailing_attr}`");
            }
            // LLVM's text reader translates legacy readnone to memory(none).
            // The native path must preserve the same effect: MemoryEffects
            // encodes NoModRef for every location as zero.
            let kind = inkwell::attributes::Attribute::get_named_enum_kind_id("memory");
            if kind == 0 {
                bail!("LLVM has no memory-effect callsite attribute");
            }
            #[cfg(test)]
            let omit =
                std::env::var("PERRY_B4_SABOTAGE").ok().as_deref() == Some("asm_memory_effect");
            #[cfg(not(test))]
            let omit = false;
            if !omit {
                site.add_attribute(
                    inkwell::attributes::AttributeLoc::Function,
                    self.ctx.create_enum_attribute(kind, 0),
                );
            }
            rest.trim_start()
        } else {
            trailing_attr
        };
        // `nounwind` (the root box, `function/precise_roots.rs`): keeps the
        // asm a `call` when a body is inlined into a `try`.
        let trailing_attr = if let Some(rest) = trailing_attr.strip_prefix("nounwind") {
            if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
                bail!("malformed inline-asm callsite attribute `{trailing_attr}`");
            }
            let kind = inkwell::attributes::Attribute::get_named_enum_kind_id("nounwind");
            site.add_attribute(
                inkwell::attributes::AttributeLoc::Function,
                self.ctx.create_enum_attribute(kind, 0),
            );
            rest.trim_start()
        } else {
            trailing_attr
        };
        let mut has_gc_leaf = false;
        match trailing_attr {
            "" => {}
            other if other.starts_with('"') => {
                let (k, v) = match other.split_once("\"=\"") {
                    Some((k, v)) => (k.trim_matches('"'), v.trim_matches('"')),
                    None => (other.trim_matches('"'), ""),
                };
                if k.is_empty() {
                    bail!("malformed inline-asm callsite string attribute `{other}`");
                }
                has_gc_leaf = k == "gc-leaf-function";
                site.add_attribute(
                    inkwell::attributes::AttributeLoc::Function,
                    self.ctx.create_string_attribute(k, v),
                );
            }
            other => bail!("unknown inline-asm callsite attribute `{other}`"),
        }
        // Perry-emitted inline asm never calls back into the runtime, so it
        // can never reach a safepoint. Without this, RS4GC statepoint-wraps
        // the call and produces IR the verifier rejects (#8121).
        if !has_gc_leaf {
            site.add_attribute(
                inkwell::attributes::AttributeLoc::Function,
                self.ctx.create_string_attribute("gc-leaf-function", ""),
            );
        }
        match site.try_as_basic_value() {
            inkwell::values::ValueKind::Basic(v) => Ok(Some(v)),
            _ => Ok(None),
        }
    }

    fn binary_or_cast(&mut self, dst: &str, op: &str, rest: &str) -> Result<BasicValueEnum<'ctx>> {
        let name = dst.trim_start_matches('%');
        // Casts: `OP T V to T2`
        if let Some((src, dst_ty_tok)) = rest.rsplit_once(" to ") {
            let (sty, stok) = ty_and_val(src)?;
            let sty_t = basic_type(self.ctx, sty)?;
            let v = self.val(sty_t, stok)?;
            let dty = basic_type(self.ctx, dst_ty_tok.trim())?;
            let out = match op {
                "bitcast" => self.builder.build_bit_cast(v, dty, name).map_err(be)?,
                "zext" => self
                    .builder
                    .build_int_z_extend(v.into_int_value(), dty.into_int_type(), name)
                    .map_err(be)?
                    .into(),
                "sext" => self
                    .builder
                    .build_int_s_extend(v.into_int_value(), dty.into_int_type(), name)
                    .map_err(be)?
                    .into(),
                "trunc" => self
                    .builder
                    .build_int_truncate(v.into_int_value(), dty.into_int_type(), name)
                    .map_err(be)?
                    .into(),
                "fptosi" => self
                    .builder
                    .build_float_to_signed_int(v.into_float_value(), dty.into_int_type(), name)
                    .map_err(be)?
                    .into(),
                "fptoui" => self
                    .builder
                    .build_float_to_unsigned_int(v.into_float_value(), dty.into_int_type(), name)
                    .map_err(be)?
                    .into(),
                "sitofp" => self
                    .builder
                    .build_signed_int_to_float(v.into_int_value(), dty.into_float_type(), name)
                    .map_err(be)?
                    .into(),
                "uitofp" => self
                    .builder
                    .build_unsigned_int_to_float(v.into_int_value(), dty.into_float_type(), name)
                    .map_err(be)?
                    .into(),
                "fpext" => self
                    .builder
                    .build_float_ext(v.into_float_value(), dty.into_float_type(), name)
                    .map_err(be)?
                    .into(),
                "fptrunc" => self
                    .builder
                    .build_float_trunc(v.into_float_value(), dty.into_float_type(), name)
                    .map_err(be)?
                    .into(),
                "ptrtoint" => self
                    .builder
                    .build_ptr_to_int(v.into_pointer_value(), dty.into_int_type(), name)
                    .map_err(be)?
                    .into(),
                "inttoptr" => self
                    .builder
                    .build_int_to_ptr(v.into_int_value(), dty.into_pointer_type(), name)
                    .map_err(be)?
                    .into(),
                other => bail!("unknown cast `{other}`"),
            };
            return Ok(out);
        }

        // icmp / fcmp
        if op == "icmp" || op == "fcmp" {
            let (pred, rest2) = rest.split_once(' ').ok_or_else(|| anyhow!("bad {op}"))?;
            let parts = split_top_level(rest2);
            if parts.len() != 2 {
                bail!("bad {op} operands");
            }
            let (ty_tok, atok) = ty_and_val(&parts[0])?;
            let ty = basic_type(self.ctx, ty_tok)?;
            let a = self.val(ty, atok)?;
            let b2 = self.val(ty, parts[1].trim())?;
            let out: BasicValueEnum = if op == "icmp" {
                // `icmp eq ptr %x, null` is common (null checks) — pointers
                // compare directly, same as the text form.
                if a.is_pointer_value() {
                    self.builder
                        .build_int_compare(
                            int_pred(pred)?,
                            a.into_pointer_value(),
                            b2.into_pointer_value(),
                            name,
                        )
                        .map_err(be)?
                        .into()
                } else {
                    self.builder
                        .build_int_compare(
                            int_pred(pred)?,
                            a.into_int_value(),
                            b2.into_int_value(),
                            name,
                        )
                        .map_err(be)?
                        .into()
                }
            } else {
                self.builder
                    .build_float_compare(
                        float_pred(pred)?,
                        a.into_float_value(),
                        b2.into_float_value(),
                        name,
                    )
                    .map_err(be)?
                    .into()
            };
            return Ok(out);
        }

        // Binary ops: `[flags] T A, B` where op may carry nsw/nuw/fmf tokens.
        let op_base = op;
        let mut rest2 = rest;
        let mut flag_tokens: Vec<&str> = Vec::new();
        loop {
            let (first, r) = rest2.split_once(' ').unwrap_or((rest2, ""));
            match first {
                "nsw" | "nuw" | "reassoc" | "contract" | "arcp" | "afn" | "fast" | "nnan"
                | "ninf" | "nsz" | "exact" | "disjoint" => {
                    flag_tokens.push(first);
                    rest2 = r;
                }
                _ => break,
            }
        }
        let parts = split_top_level(rest2);
        if parts.len() != 2 {
            bail!("bad binary op `{op}` operands: {rest}");
        }
        let (ty_tok, atok) = ty_and_val(&parts[0])?;
        let ty = basic_type(self.ctx, ty_tok)?;
        let a = self.val(ty, atok)?;
        let b2 = self.val(ty, parts[1].trim())?;
        let nm = name;
        if let (BasicValueEnum::VectorValue(av), BasicValueEnum::VectorValue(bv)) = (a, b2) {
            // `expr/channel.rs` emits `mul`/`add` over `<4 x i32>`. The scalar
            // arms below reach their operands through `into_int_value()`,
            // which panics on a vector instead of erroring, so split first.
            let out = self.vector_binary(op_base, nm, av, bv)?;
            apply_flags(out.as_instruction_value(), &flag_tokens);
            return Ok(out);
        }
        let out: BasicValueEnum = match op_base {
            "add" => self
                .builder
                .build_int_add(a.into_int_value(), b2.into_int_value(), nm)
                .map_err(be)?
                .into(),
            "sub" => self
                .builder
                .build_int_sub(a.into_int_value(), b2.into_int_value(), nm)
                .map_err(be)?
                .into(),
            "mul" => self
                .builder
                .build_int_mul(a.into_int_value(), b2.into_int_value(), nm)
                .map_err(be)?
                .into(),
            "sdiv" => self
                .builder
                .build_int_signed_div(a.into_int_value(), b2.into_int_value(), nm)
                .map_err(be)?
                .into(),
            "udiv" => self
                .builder
                .build_int_unsigned_div(a.into_int_value(), b2.into_int_value(), nm)
                .map_err(be)?
                .into(),
            "srem" => self
                .builder
                .build_int_signed_rem(a.into_int_value(), b2.into_int_value(), nm)
                .map_err(be)?
                .into(),
            "urem" => self
                .builder
                .build_int_unsigned_rem(a.into_int_value(), b2.into_int_value(), nm)
                .map_err(be)?
                .into(),
            "and" => self
                .builder
                .build_and(a.into_int_value(), b2.into_int_value(), nm)
                .map_err(be)?
                .into(),
            "or" => self
                .builder
                .build_or(a.into_int_value(), b2.into_int_value(), nm)
                .map_err(be)?
                .into(),
            "xor" => self
                .builder
                .build_xor(a.into_int_value(), b2.into_int_value(), nm)
                .map_err(be)?
                .into(),
            "shl" => self
                .builder
                .build_left_shift(a.into_int_value(), b2.into_int_value(), nm)
                .map_err(be)?
                .into(),
            "lshr" => self
                .builder
                .build_right_shift(a.into_int_value(), b2.into_int_value(), false, nm)
                .map_err(be)?
                .into(),
            "ashr" => self
                .builder
                .build_right_shift(a.into_int_value(), b2.into_int_value(), true, nm)
                .map_err(be)?
                .into(),
            "fadd" => self
                .builder
                .build_float_add(a.into_float_value(), b2.into_float_value(), nm)
                .map_err(be)?
                .into(),
            "fsub" => self
                .builder
                .build_float_sub(a.into_float_value(), b2.into_float_value(), nm)
                .map_err(be)?
                .into(),
            "fmul" => self
                .builder
                .build_float_mul(a.into_float_value(), b2.into_float_value(), nm)
                .map_err(be)?
                .into(),
            "fdiv" => self
                .builder
                .build_float_div(a.into_float_value(), b2.into_float_value(), nm)
                .map_err(be)?
                .into(),
            "frem" => self
                .builder
                .build_float_rem(a.into_float_value(), b2.into_float_value(), nm)
                .map_err(be)?
                .into(),
            other => bail!("unknown instruction `{other}`"),
        };
        apply_flags(out.as_instruction_value(), &flag_tokens);
        Ok(out)
    }

    /// Construct one typed instruction directly — the no-text fast path.
    /// Each arm mirrors the corresponding string-parser arm exactly; the
    /// parser remains authoritative for `Raw` lines and the corpus tests.
    fn typed(&mut self, inst: &crate::inst::LlInst) -> Result<()> {
        use crate::inst::{LlInst as I, LoadFlavor as LF};
        if !self.positioned {
            bail!("instruction before first block label");
        }
        self.typed_count += 1;
        match inst {
            I::Raw(_) => unreachable!("Raw goes through the line reader"),
            I::Bin {
                dst,
                op,
                pre,
                ty,
                a,
                b,
            } => {
                let t = basic_type(self.ctx, ty)?;
                let av = self.val(t, a)?;
                let bv = self.val(t, b)?;
                let name = dst.trim_start_matches('%');
                let out: BasicValueEnum = match *op {
                    "add" => self
                        .builder
                        .build_int_add(av.into_int_value(), bv.into_int_value(), name)
                        .map_err(be)?
                        .into(),
                    "sub" => self
                        .builder
                        .build_int_sub(av.into_int_value(), bv.into_int_value(), name)
                        .map_err(be)?
                        .into(),
                    "mul" => self
                        .builder
                        .build_int_mul(av.into_int_value(), bv.into_int_value(), name)
                        .map_err(be)?
                        .into(),
                    "sdiv" => self
                        .builder
                        .build_int_signed_div(av.into_int_value(), bv.into_int_value(), name)
                        .map_err(be)?
                        .into(),
                    "srem" => self
                        .builder
                        .build_int_signed_rem(av.into_int_value(), bv.into_int_value(), name)
                        .map_err(be)?
                        .into(),
                    "and" => self
                        .builder
                        .build_and(av.into_int_value(), bv.into_int_value(), name)
                        .map_err(be)?
                        .into(),
                    "or" => self
                        .builder
                        .build_or(av.into_int_value(), bv.into_int_value(), name)
                        .map_err(be)?
                        .into(),
                    "xor" => self
                        .builder
                        .build_xor(av.into_int_value(), bv.into_int_value(), name)
                        .map_err(be)?
                        .into(),
                    "shl" => self
                        .builder
                        .build_left_shift(av.into_int_value(), bv.into_int_value(), name)
                        .map_err(be)?
                        .into(),
                    "lshr" => self
                        .builder
                        .build_right_shift(av.into_int_value(), bv.into_int_value(), false, name)
                        .map_err(be)?
                        .into(),
                    "ashr" => self
                        .builder
                        .build_right_shift(av.into_int_value(), bv.into_int_value(), true, name)
                        .map_err(be)?
                        .into(),
                    "fadd" => self
                        .builder
                        .build_float_add(av.into_float_value(), bv.into_float_value(), name)
                        .map_err(be)?
                        .into(),
                    "fsub" => self
                        .builder
                        .build_float_sub(av.into_float_value(), bv.into_float_value(), name)
                        .map_err(be)?
                        .into(),
                    "fmul" => self
                        .builder
                        .build_float_mul(av.into_float_value(), bv.into_float_value(), name)
                        .map_err(be)?
                        .into(),
                    "fdiv" => self
                        .builder
                        .build_float_div(av.into_float_value(), bv.into_float_value(), name)
                        .map_err(be)?
                        .into(),
                    "frem" => self
                        .builder
                        .build_float_rem(av.into_float_value(), bv.into_float_value(), name)
                        .map_err(be)?
                        .into(),
                    other => bail!("typed Bin: unknown op `{other}`"),
                };
                if !pre.is_empty() {
                    let toks: Vec<&str> = pre.split_whitespace().collect();
                    apply_flags(out.as_instruction_value(), &toks);
                }
                self.def(dst, out)
            }
            I::FNeg { dst, pre, a } => {
                let t = basic_type(self.ctx, "double")?;
                let av = self.val(t, a)?;
                let out: BasicValueEnum = self
                    .builder
                    .build_float_neg(av.into_float_value(), dst.trim_start_matches('%'))
                    .map_err(be)?
                    .into();
                if !pre.is_empty() {
                    let toks: Vec<&str> = pre.split_whitespace().collect();
                    apply_flags(out.as_instruction_value(), &toks);
                }
                self.def(dst, out)
            }
            I::Freeze { dst, ty, a } => {
                let t = basic_type(self.ctx, ty)?;
                let av = self.val(t, a)?;
                let out = self.freeze(dst, av)?;
                self.def(dst, out)
            }
            // #10779: `ty` was hardcoded `"double"` here and in `inst.rs`.
            // Kept on one line: this file sits against the 2000-line gate.
            #[rustfmt::skip]
            I::FCmp { dst, pred, ty, a, b } => {
                let t = basic_type(self.ctx, ty)?;
                let av = self.val(t, a)?;
                let bv = self.val(t, b)?;
                let out: BasicValueEnum = self
                    .builder
                    .build_float_compare(
                        float_pred(pred)?,
                        av.into_float_value(),
                        bv.into_float_value(),
                        dst.trim_start_matches('%'),
                    )
                    .map_err(be)?
                    .into();
                self.def(dst, out)
            }
            I::ICmp {
                dst,
                pred,
                ty,
                a,
                b,
            } => {
                let t = basic_type(self.ctx, ty)?;
                let av = self.val(t, a)?;
                let bv = self.val(t, b)?;
                let name = dst.trim_start_matches('%');
                let out: BasicValueEnum = if av.is_pointer_value() {
                    self.builder
                        .build_int_compare(
                            int_pred(pred)?,
                            av.into_pointer_value(),
                            bv.into_pointer_value(),
                            name,
                        )
                        .map_err(be)?
                        .into()
                } else {
                    self.builder
                        .build_int_compare(
                            int_pred(pred)?,
                            av.into_int_value(),
                            bv.into_int_value(),
                            name,
                        )
                        .map_err(be)?
                        .into()
                };
                self.def(dst, out)
            }
            I::Alloca { dst, ty } => {
                let t = basic_type(self.ctx, ty)?;
                let out = self
                    .builder
                    .build_alloca(t, dst.trim_start_matches('%'))
                    .map_err(be)?;
                self.def(dst, out.into())
            }
            I::Load {
                dst,
                ty,
                ptr,
                flavor,
            } => {
                let t = basic_type(self.ctx, ty)?;
                let p = self
                    .val(self.ctx.ptr_type(AddressSpace::default()).into(), ptr)?
                    .into_pointer_value();
                let v = self
                    .builder
                    .build_load(t, p, dst.trim_start_matches('%'))
                    .map_err(be)?;
                match flavor {
                    LF::Plain => {}
                    LF::Aligned(n) => {
                        let _ = v.as_instruction_value().map(|i| i.set_alignment(*n));
                    }
                    LF::Volatile => {
                        let _ = v.as_instruction_value().map(|i| i.set_volatile(true));
                    }
                    LF::AtomicMonotonic(n) => {
                        if let Some(i) = v.as_instruction_value() {
                            unsafe {
                                llvm_sys::core::LLVMSetOrdering(
                                    i.as_value_ref(),
                                    llvm_sys::LLVMAtomicOrdering::LLVMAtomicOrderingMonotonic,
                                )
                            };
                            let _ = i.set_alignment(*n);
                        }
                    }
                    LF::AtomicUnordered(n) => {
                        if let Some(i) = v.as_instruction_value() {
                            unsafe {
                                llvm_sys::core::LLVMSetOrdering(
                                    i.as_value_ref(),
                                    llvm_sys::LLVMAtomicOrdering::LLVMAtomicOrderingUnordered,
                                )
                            };
                            let _ = i.set_alignment(*n);
                        }
                    }
                    LF::AtomicAcquire(n) => {
                        if let Some(i) = v.as_instruction_value() {
                            unsafe {
                                llvm_sys::core::LLVMSetOrdering(
                                    i.as_value_ref(),
                                    llvm_sys::LLVMAtomicOrdering::LLVMAtomicOrderingAcquire,
                                )
                            };
                            let _ = i.set_alignment(*n);
                        }
                    }
                    LF::AtomicSeqCst(n) => {
                        if let Some(i) = v.as_instruction_value() {
                            unsafe {
                                llvm_sys::core::LLVMSetOrdering(
                                    i.as_value_ref(),
                                    llvm_sys::LLVMAtomicOrdering::LLVMAtomicOrderingSequentiallyConsistent,
                                )
                            };
                            let _ = i.set_alignment(*n);
                        }
                    }
                    LF::Invariant => {
                        if let Some(i) = v.as_instruction_value() {
                            set_invariant_load(self.ctx, i);
                        }
                    }
                }
                self.def(dst, v)
            }
            I::Store {
                ty,
                val,
                ptr,
                volatile,
                align,
            } => {
                let t = basic_type(self.ctx, ty)?;
                let v = self.val(t, val)?;
                let p = self
                    .val(self.ctx.ptr_type(AddressSpace::default()).into(), ptr)?
                    .into_pointer_value();
                let inst = self.builder.build_store(p, v).map_err(be)?;
                if *volatile {
                    let _ = inst.set_volatile(true);
                }
                if let Some(n) = align {
                    let _ = inst.set_alignment(*n);
                }
                Ok(())
            }
            I::Cast {
                dst,
                op,
                from,
                v,
                to,
            } => {
                let sty = basic_type(self.ctx, from)?;
                let sv = self.val(sty, v)?;
                let dty = basic_type(self.ctx, to)?;
                let name = dst.trim_start_matches('%');
                let out: BasicValueEnum = match *op {
                    "bitcast" => self.builder.build_bit_cast(sv, dty, name).map_err(be)?,
                    "zext" => self
                        .builder
                        .build_int_z_extend(sv.into_int_value(), dty.into_int_type(), name)
                        .map_err(be)?
                        .into(),
                    "sext" => self
                        .builder
                        .build_int_s_extend(sv.into_int_value(), dty.into_int_type(), name)
                        .map_err(be)?
                        .into(),
                    "trunc" => self
                        .builder
                        .build_int_truncate(sv.into_int_value(), dty.into_int_type(), name)
                        .map_err(be)?
                        .into(),
                    "fptosi" => self
                        .builder
                        .build_float_to_signed_int(sv.into_float_value(), dty.into_int_type(), name)
                        .map_err(be)?
                        .into(),
                    "fptoui" => self
                        .builder
                        .build_float_to_unsigned_int(
                            sv.into_float_value(),
                            dty.into_int_type(),
                            name,
                        )
                        .map_err(be)?
                        .into(),
                    "sitofp" => self
                        .builder
                        .build_signed_int_to_float(sv.into_int_value(), dty.into_float_type(), name)
                        .map_err(be)?
                        .into(),
                    "uitofp" => self
                        .builder
                        .build_unsigned_int_to_float(
                            sv.into_int_value(),
                            dty.into_float_type(),
                            name,
                        )
                        .map_err(be)?
                        .into(),
                    "fpext" => self
                        .builder
                        .build_float_ext(sv.into_float_value(), dty.into_float_type(), name)
                        .map_err(be)?
                        .into(),
                    "fptrunc" => self
                        .builder
                        .build_float_trunc(sv.into_float_value(), dty.into_float_type(), name)
                        .map_err(be)?
                        .into(),
                    "ptrtoint" => self
                        .builder
                        .build_ptr_to_int(sv.into_pointer_value(), dty.into_int_type(), name)
                        .map_err(be)?
                        .into(),
                    "inttoptr" => self
                        .builder
                        .build_int_to_ptr(sv.into_int_value(), dty.into_pointer_type(), name)
                        .map_err(be)?
                        .into(),
                    other => bail!("typed Cast: unknown op `{other}`"),
                };
                self.def(dst, out)
            }
            I::Select {
                dst,
                cond_ty,
                cond,
                ty,
                a,
                b,
            } => {
                let ct = basic_type(self.ctx, cond_ty)?;
                let cv = self.val(ct, cond)?;
                let t = basic_type(self.ctx, ty)?;
                let av = self.val(t, a)?;
                let bv = self.val(t, b)?;
                let out = self
                    .builder
                    .build_select(cv.into_int_value(), av, bv, dst.trim_start_matches('%'))
                    .map_err(be)?;
                self.def(dst, out)
            }
            I::Call {
                dst,
                ret,
                callee,
                args,
                cconv,
                gc_leaf,
                no_inline,
                cold,
                frame,
            } => {
                let mut argv: Vec<BasicMetadataValueEnum> = Vec::with_capacity(args.len());
                let mut argtys: Vec<inkwell::types::BasicMetadataTypeEnum> =
                    Vec::with_capacity(args.len());
                for (t, v) in args {
                    let (value, ty) = self.call_arg(t, v)?;
                    argv.push(value);
                    argtys.push(ty);
                }
                let fn_ty = fn_type_of(self.ctx, ret, &argtys)?;
                let f = match self.module.get_function(callee) {
                    Some(f) => f,
                    None if callee.starts_with("llvm.") => {
                        self.module.add_function(callee, fn_ty, None)
                    }
                    None => bail!("call to undeclared @{callee}"),
                };
                let site = self
                    .builder
                    .build_indirect_call(
                        fn_ty,
                        f.as_global_value().as_pointer_value(),
                        &argv,
                        dst.as_deref()
                            .map(|d| d.trim_start_matches('%'))
                            .unwrap_or(""),
                    )
                    .map_err(be)?;
                match cconv {
                    None => {}
                    Some(cc) if *cc == crate::inst::PRESERVE_NONE_CC => {
                        site.set_call_convention(LLVM_CC_PRESERVE_NONE);
                    }
                    Some("preserve_mostcc") => site.set_call_convention(LLVM_CC_PRESERVE_MOST),
                    // Closed dialect: an unknown token is a construction bug,
                    // not something to normalize away silently.
                    Some(cc) => bail!("unknown calling-convention token `{cc}`"),
                }
                if *cold {
                    let id = inkwell::attributes::Attribute::get_named_enum_kind_id("cold");
                    site.add_attribute(
                        inkwell::attributes::AttributeLoc::Function,
                        self.ctx.create_enum_attribute(id, 0),
                    );
                }
                if *no_inline {
                    let id = inkwell::attributes::Attribute::get_named_enum_kind_id("noinline");
                    site.add_attribute(
                        inkwell::attributes::AttributeLoc::Function,
                        self.ctx.create_enum_attribute(id, 0),
                    );
                }
                if let Some(symbol) = frame {
                    site.add_attribute(
                        inkwell::attributes::AttributeLoc::Function,
                        self.ctx
                            .create_string_attribute(crate::function::COPIED_FRAME_ATTR, symbol),
                    );
                }
                if *gc_leaf {
                    site.add_attribute(
                        inkwell::attributes::AttributeLoc::Function,
                        self.ctx.create_string_attribute("gc-leaf-function", ""),
                    );
                }
                if let Some(d) = dst {
                    match site.try_as_basic_value() {
                        inkwell::values::ValueKind::Basic(v) => self.def(d, v)?,
                        other => bail!("typed call expected a value, got {other:?}"),
                    }
                }
                Ok(())
            }
            I::CallIndirect {
                dst,
                ret,
                fptr,
                args,
                gc_leaf,
                cold,
                frame,
            } => {
                let mut argv: Vec<BasicMetadataValueEnum> = Vec::with_capacity(args.len());
                let mut argtys: Vec<inkwell::types::BasicMetadataTypeEnum> =
                    Vec::with_capacity(args.len());
                for (t, v) in args {
                    let (value, ty) = self.call_arg(t, v)?;
                    argv.push(value);
                    argtys.push(ty);
                }
                let fn_ty = fn_type_of(self.ctx, ret, &argtys)?;
                let fp = self
                    .val(self.ctx.ptr_type(AddressSpace::default()).into(), fptr)?
                    .into_pointer_value();
                let site = self
                    .builder
                    .build_indirect_call(fn_ty, fp, &argv, dst.trim_start_matches('%'))
                    .map_err(be)?;
                if *cold {
                    let id = inkwell::attributes::Attribute::get_named_enum_kind_id("cold");
                    site.add_attribute(
                        inkwell::attributes::AttributeLoc::Function,
                        self.ctx.create_enum_attribute(id, 0),
                    );
                }
                if let Some(symbol) = frame {
                    site.add_attribute(
                        inkwell::attributes::AttributeLoc::Function,
                        self.ctx
                            .create_string_attribute(crate::function::COPIED_FRAME_ATTR, symbol),
                    );
                }
                if *gc_leaf {
                    site.add_attribute(
                        inkwell::attributes::AttributeLoc::Function,
                        self.ctx.create_string_attribute("gc-leaf-function", ""),
                    );
                }
                match site.try_as_basic_value() {
                    inkwell::values::ValueKind::Basic(v) => self.def(dst, v),
                    other => bail!("typed indirect call expected a value, got {other:?}"),
                }
            }
            I::AsmBarrier => {
                let void_fn = self.ctx.void_type().fn_type(&[], false);
                let ptr = self.ctx.create_inline_asm(
                    void_fn,
                    String::new(),
                    String::new(),
                    true,
                    false,
                    None,
                    false,
                );
                let site = self
                    .builder
                    .build_indirect_call(void_fn, ptr, &[], "")
                    .map_err(be)?;
                // The empty barrier can never reach a safepoint; the
                // exemption keeps RS4GC from statepoint-wrapping inline asm
                // into invalid IR (#8121).
                site.add_attribute(
                    inkwell::attributes::AttributeLoc::Function,
                    self.ctx.create_string_attribute("gc-leaf-function", ""),
                );
                Ok(())
            }
            I::Br { label, meta } => {
                let b = self.block(label);
                let inst = self.builder.build_unconditional_branch(b).map_err(be)?;
                self.branch_meta(inst, meta.as_deref())
            }
            I::CondBr { cond, t, f, meta } => {
                let cv = self.val(self.ctx.bool_type().into(), cond)?;
                let tb = self.block(t);
                let fb = self.block(f);
                let inst = self
                    .builder
                    .build_conditional_branch(cv.into_int_value(), tb, fb)
                    .map_err(be)?;
                self.branch_meta(inst, meta.as_deref())
            }
            I::Ret { ty, val } => {
                let t = basic_type(self.ctx, ty)?;
                let v = self.val(t, val)?;
                self.builder.build_return(Some(&v)).map_err(be)?;
                Ok(())
            }
            I::RetVoid => {
                self.builder.build_return(None).map_err(be)?;
                Ok(())
            }
            I::Unreachable => {
                self.builder.build_unreachable().map_err(be)?;
                Ok(())
            }
            I::Gep {
                dst,
                inbounds,
                ty,
                ptr,
                idxs,
            } => {
                let pointee = basic_type(self.ctx, ty)?;
                let p = self
                    .val(self.ctx.ptr_type(AddressSpace::default()).into(), ptr)?
                    .into_pointer_value();
                let mut iv = Vec::with_capacity(idxs.len());
                for (t, v) in idxs {
                    iv.push(self.val(basic_type(self.ctx, t)?, v)?.into_int_value());
                }
                let name = dst.trim_start_matches('%');
                let out = unsafe {
                    if *inbounds {
                        self.builder.build_in_bounds_gep(pointee, p, &iv, name)
                    } else {
                        self.builder.build_gep(pointee, p, &iv, name)
                    }
                }
                .map_err(be)?;
                self.def(dst, out.into())
            }
            I::Phi { dst, ty, pairs } => {
                let t = basic_type(self.ctx, ty)?;
                let phi = self
                    .builder
                    .build_phi(t, dst.trim_start_matches('%'))
                    .map_err(be)?;
                self.def(dst, phi.as_basic_value())?;
                self.pending_phis.push((phi, t, pairs.clone()));
                Ok(())
            }
        }
    }

    fn finish(mut self) -> Result<(usize, usize)> {
        // Phi incomings resolve against the COMPLETE value map — no
        // placeholders here; an unknown register at this point is a bug.
        for (phi, ty, incs) in std::mem::take(&mut self.pending_phis) {
            for (vtok, btok) in incs {
                let block = *self
                    .blocks
                    .get(&btok)
                    .ok_or_else(|| anyhow!("phi references unknown block %{btok}"))?;
                let v = if vtok.starts_with('%') {
                    *self
                        .vals
                        .get(&vtok)
                        .ok_or_else(|| anyhow!("phi references undefined register {vtok}"))?
                } else {
                    constant(self.ctx, self.module, ty, &vtok)?
                };
                phi.add_incoming(&[(&v as &dyn BasicValue, block)]);
            }
        }
        if let Some(name) = self.placeholders.keys().next() {
            bail!("register {name} was used but never defined");
        }
        Ok((self.typed_count, self.raw_count))
    }
}
