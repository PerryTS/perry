//! Atomic memory instructions for the in-process LLVM reader: `store atomic`,
//! `atomicrmw`, `cmpxchg`, and the `extractvalue` that reads a `cmpxchg`
//! result.
//!
//! Split out of `dialect/mod.rs` like `vector.rs`. The closed set is what
//! perry-codegen emits: the inline `Atomics` operations
//! (`lower_call/atomics_inline.rs`) on one 8-, 16-, 32- or 64-bit integer
//! element, always `seq_cst`, as ECMA-262 requires of every `Atomics` access,
//! and `unordered` stores of plain elements in shared storage.
//! `atomic` loads are read by the `load` arm of `mod.rs`.

use anyhow::{anyhow, bail, Result};
use inkwell::values::{AsValueRef, BasicValueEnum};
use inkwell::AtomicOrdering;
use inkwell::AtomicRMWBinOp;
use llvm_sys::LLVMAtomicOrdering;

use super::{
    attach_trailing_metadata, basic_type, be, set_alignment_if_any, split_top_level, ty_and_val,
    FnReader,
};

fn ordering(tok: &str) -> Result<AtomicOrdering> {
    Ok(match tok {
        "seq_cst" => AtomicOrdering::SequentiallyConsistent,
        "acq_rel" => AtomicOrdering::AcquireRelease,
        "acquire" => AtomicOrdering::Acquire,
        "release" => AtomicOrdering::Release,
        "monotonic" => AtomicOrdering::Monotonic,
        other => bail!("unsupported atomic ordering `{other}`"),
    })
}

fn rmw_op(tok: &str) -> Result<AtomicRMWBinOp> {
    Ok(match tok {
        "xchg" => AtomicRMWBinOp::Xchg,
        "add" => AtomicRMWBinOp::Add,
        "sub" => AtomicRMWBinOp::Sub,
        "and" => AtomicRMWBinOp::And,
        "or" => AtomicRMWBinOp::Or,
        "xor" => AtomicRMWBinOp::Xor,
        other => bail!("atomicrmw `{other}` is not emitted by perry-codegen"),
    })
}

/// `"ptr %p seq_cst"` -> (`"ptr %p"`, ordering): the ordering keywords trail
/// the last operand.
fn trailing_orderings(part: &str, count: usize) -> Result<(&str, Vec<AtomicOrdering>)> {
    let mut rest = part.trim();
    let mut out = Vec::new();
    for _ in 0..count {
        let (head, tok) = rest
            .rsplit_once(char::is_whitespace)
            .ok_or_else(|| anyhow!("missing atomic ordering in `{part}`"))?;
        out.push(ordering(tok)?);
        rest = head.trim();
    }
    out.reverse();
    Ok((rest, out))
}

/// The ordering of a load or store. It is set through the C API: inkwell's
/// `AtomicOrdering` cannot name `unordered`, the ordering of a plain element
/// of shared storage (`byte_cell::LaneMem`).
fn access_ordering(tok: &str) -> Result<LLVMAtomicOrdering> {
    Ok(match tok {
        "seq_cst" => LLVMAtomicOrdering::LLVMAtomicOrderingSequentiallyConsistent,
        "acquire" => LLVMAtomicOrdering::LLVMAtomicOrderingAcquire,
        "release" => LLVMAtomicOrdering::LLVMAtomicOrderingRelease,
        "monotonic" => LLVMAtomicOrdering::LLVMAtomicOrderingMonotonic,
        "unordered" => LLVMAtomicOrdering::LLVMAtomicOrderingUnordered,
        other => bail!("unsupported atomic ordering `{other}`"),
    })
}

impl<'ctx, 'm> FnReader<'ctx, 'm> {
    /// `store atomic T V, ptr P <ordering>, align N[, !kind ...]`
    pub(super) fn atomic_store(&mut self, rest: &str) -> Result<()> {
        let parts = split_top_level(rest);
        if parts.len() < 3 {
            bail!("bad store atomic (an alignment is required): {rest}");
        }
        let (vty, vtok) = ty_and_val(&parts[0])?;
        let v = self.val(basic_type(self.ctx, vty)?, vtok)?;
        let (pointer, order) = parts[1]
            .trim()
            .rsplit_once(char::is_whitespace)
            .ok_or_else(|| anyhow!("missing atomic ordering in `{rest}`"))?;
        let order = access_ordering(order)?;
        let (pty, ptok) = ty_and_val(pointer)?;
        let p = self.val(basic_type(self.ctx, pty)?, ptok)?;
        let inst = self
            .builder
            .build_store(p.into_pointer_value(), v)
            .map_err(be)?;
        // SAFETY: `inst` is the store just built, and `order` is an ordering
        // the verifier accepts on a store or reports.
        unsafe { llvm_sys::core::LLVMSetOrdering(inst.as_value_ref(), order) };
        set_alignment_if_any(Some(inst), rest);
        attach_trailing_metadata(self.ctx, self.metadata, Some(inst), &parts[2..])
    }

    /// `atomicrmw OP ptr P, T V <ordering>[, align N]`
    pub(super) fn atomic_rmw(&mut self, rest: &str) -> Result<BasicValueEnum<'ctx>> {
        let (op, operands) = rest
            .split_once(' ')
            .ok_or_else(|| anyhow!("bad atomicrmw: {rest}"))?;
        let op = rmw_op(op)?;
        let parts = split_top_level(operands);
        if parts.len() < 2 {
            bail!("bad atomicrmw operands: {rest}");
        }
        let (pty, ptok) = ty_and_val(&parts[0])?;
        let p = self.val(basic_type(self.ctx, pty)?, ptok)?;
        let (value, ords) = trailing_orderings(&parts[1], 1)?;
        let (vty, vtok) = ty_and_val(value)?;
        let v = self.val(basic_type(self.ctx, vty)?, vtok)?;
        let out = self
            .builder
            .build_atomicrmw(op, p.into_pointer_value(), v.into_int_value(), ords[0])
            .map_err(be)?;
        Ok(out.into())
    }

    /// `cmpxchg ptr P, T E, T N <success> <failure>[, align N]`: a
    /// `{ T, i1 }` value, read by [`Self::extract_value`].
    pub(super) fn cmpxchg(&mut self, rest: &str) -> Result<BasicValueEnum<'ctx>> {
        let parts = split_top_level(rest);
        if parts.len() < 3 {
            bail!("bad cmpxchg operands: {rest}");
        }
        let (pty, ptok) = ty_and_val(&parts[0])?;
        let p = self.val(basic_type(self.ctx, pty)?, ptok)?;
        let (ety, etok) = ty_and_val(&parts[1])?;
        let ty = basic_type(self.ctx, ety)?;
        let expected = self.val(ty, etok)?;
        let (new, ords) = trailing_orderings(&parts[2], 2)?;
        let (_nty, ntok) = ty_and_val(new)?;
        let replacement = self.val(ty, ntok)?;
        let out = self
            .builder
            .build_cmpxchg(
                p.into_pointer_value(),
                expected.into_int_value(),
                replacement.into_int_value(),
                ords[0],
                ords[1],
            )
            .map_err(be)?;
        Ok(out.into())
    }

    /// `extractvalue { T, i1 } V, IDX` of a `cmpxchg` result.
    pub(super) fn extract_value(&mut self, dst: &str, rest: &str) -> Result<BasicValueEnum<'ctx>> {
        let parts = split_top_level(rest);
        if parts.len() != 2 {
            bail!("bad extractvalue operands: {rest}");
        }
        let (_ty, tok) = ty_and_val(&parts[0])?;
        let aggregate = *self
            .vals
            .get(tok.trim())
            .ok_or_else(|| anyhow!("extractvalue of an undefined aggregate `{tok}`"))?;
        let BasicValueEnum::StructValue(aggregate) = aggregate else {
            bail!("extractvalue of a non-struct value `{tok}`");
        };
        let index: u32 = parts[1]
            .trim()
            .parse()
            .map_err(|_| anyhow!("bad extractvalue index `{}`", parts[1]))?;
        self.builder
            .build_extract_value(aggregate, index, dst.trim_start_matches('%'))
            .map_err(be)
    }
}
