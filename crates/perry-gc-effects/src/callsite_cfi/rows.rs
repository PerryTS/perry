//! Sample the original table at each call's last byte. The return address
//! itself can be outside the FDE (a final call to a diverging function).
use super::Target;
use gimli::{
    BaseAddresses, CallFrameInstruction as Op, CfaRule, EhFrame, EndianSlice,
    FrameDescriptionEntry, LittleEndian, Register, RegisterRule, UnwindContext, UnwindTableRow,
};
use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind};

type Reader<'a> = EndianSlice<'a, LittleEndian>;
type Fde<'a> = FrameDescriptionEntry<Reader<'a>>;

#[derive(Debug, PartialEq)]
pub(super) struct State {
    base: u64,
    offset: u64,
    saved: Vec<(u8, u64)>,
    args: u64,
}

impl State {
    pub(super) fn initial(
        fde: &Fde<'_>,
        eh: &EhFrame<Reader<'_>>,
        bases: &BaseAddresses,
    ) -> Option<Self> {
        let cie = fde.cie();
        if cie.code_alignment_factor() != 1
            || cie.data_alignment_factor() != -8
            || cie.return_address_register() != Register(16)
            || cie.is_signal_trampoline()
        {
            return None;
        }
        let mut ops = cie.instructions(eh, bases);
        let Some(Op::DefCfa { register, offset }) = ops.next().ok()? else {
            return None;
        };
        let Some(Op::Offset {
            register: Register(16),
            factored_offset: 1,
        }) = ops.next().ok()?
        else {
            return None;
        };
        while let Some(op) = ops.next().ok()? {
            if op != Op::Nop {
                return None;
            }
        }
        Some(Self {
            base: register.0.into(),
            offset,
            saved: vec![],
            args: 0,
        })
    }

    fn from_row(row: &UnwindTableRow<usize>) -> Option<Self> {
        let CfaRule::RegisterAndOffset { register, offset } = *row.cfa() else {
            return None;
        };
        if row.register(Register(16)) != Some(RegisterRule::Offset(-8)) {
            return None;
        }
        let mut saved = Vec::new();
        for &(reg, ref rule) in row.registers() {
            if reg == Register(16) {
                continue;
            }
            let RegisterRule::Offset(n) = *rule else {
                return None;
            };
            if n > 0 || n % 8 != 0 || reg.0 >= 64 {
                return None;
            }
            saved.push((reg.0 as u8, n.unsigned_abs() / 8));
        }
        saved.sort_unstable();
        Some(Self {
            base: register.0.into(),
            offset: offset.try_into().ok()?,
            saved,
            args: row.saved_args_size(),
        })
    }

    fn emit(&self, prev: &Self, out: &mut Vec<u8>) {
        if self.base != prev.base {
            out.push(gimli::DW_CFA_def_cfa.0);
            uleb(out, self.base);
            uleb(out, self.offset);
        } else if self.offset != prev.offset {
            out.push(gimli::DW_CFA_def_cfa_offset.0);
            uleb(out, self.offset);
        }
        for &(reg, _) in &prev.saved {
            if !self.saved.iter().any(|&(r, _)| r == reg) {
                out.push(gimli::DW_CFA_restore.0 | reg);
            }
        }
        for &(reg, n) in &self.saved {
            if !prev.saved.contains(&(reg, n)) {
                out.push(gimli::DW_CFA_offset.0 | reg);
                uleb(out, n);
            }
        }
        if self.args != prev.args {
            out.push(gimli::DW_CFA_GNU_args_size.0);
            uleb(out, self.args);
        }
    }
}

fn uleb(out: &mut Vec<u8>, mut n: u64) {
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
}

fn advance(out: &mut Vec<u8>, n: u32) {
    match n {
        0..=63 => out.push(gimli::DW_CFA_advance_loc.0 | n as u8),
        64..=255 => out.extend([gimli::DW_CFA_advance_loc1.0, n as u8]),
        256..=65535 => {
            out.push(gimli::DW_CFA_advance_loc2.0);
            out.extend((n as u16).to_le_bytes());
        }
        _ => {
            out.push(gimli::DW_CFA_advance_loc4.0);
            out.extend(n.to_le_bytes());
        }
    }
}

/// The first byte of each call in `code` and its last byte. `None`: an
/// undecodable instruction, or a relocation that contradicts the decoding.
/// `relocs` are the relocations in `code`, ascending; the compiler put each
/// on an operand, so one that the decoder does not find there means the
/// linear sweep lost step with the code and may have missed a call.
pub(super) fn calls(
    code: &[u8],
    relocs: impl Iterator<Item = (u64, Target)>,
    unexplained: &mut usize,
) -> Option<Vec<(u64, u64)>> {
    let mut decoder = Decoder::new(64, code, DecoderOptions::NONE);
    let mut relocs = relocs.filter(|r| r.1 != Target::Nothing).peekable();
    let mut calls = Vec::new();
    while decoder.can_decode() {
        let ins = decoder.decode();
        if ins.is_invalid() {
            return None;
        }
        while let Some((at, target)) = relocs.next_if(|r| r.0 < ins.next_ip()) {
            let at = (at - ins.ip()) as usize;
            let fields = decoder.get_constant_offsets(&ins);
            let immediate = fields.has_immediate() && at == fields.immediate_offset();
            let displacement = fields.has_displacement() && at == fields.displacement_offset();
            let branch = immediate && ins.op0_kind() == OpKind::NearBranch64;
            if !match target {
                Target::Branch => branch,
                Target::Code => branch || displacement && ins.is_ip_rel_memory_operand(),
                _ => immediate || displacement,
            } {
                *unexplained += 1;
                return None;
            }
        }
        if ins.mnemonic() == Mnemonic::Call {
            calls.push((ins.ip(), ins.next_ip() - 1));
        }
    }
    Some(calls)
}

/// The rules at the last byte of each call, as `(calls, rules)` runs. `None`:
/// a rule outside LLVM's ordinary synchronous frames.
pub(super) fn sample<'a>(
    fde: &Fde<'a>,
    eh: &EhFrame<Reader<'a>>,
    bases: &BaseAddresses,
    ctx: &mut UnwindContext<usize>,
    calls: &[(u64, u64)],
) -> Option<Vec<(usize, State)>> {
    let mut table = fde.rows(eh, bases, ctx).ok()?;
    let mut runs: Vec<(usize, State)> = vec![];
    let mut calls = calls.iter().peekable();
    while let Some(&&(_, last)) = calls.peek() {
        let row = table.next_row().ok()??;
        let ip = fde.initial_address().checked_add(last)?;
        if ip >= row.end_address() {
            continue;
        }
        if ip < row.start_address() {
            return None;
        }
        let state = State::from_row(row)?;
        let end = row.end_address() - fde.initial_address();
        let mut n = 0;
        while calls.next_if(|&&(_, last)| last < end).is_some() {
            n += 1;
        }
        match runs.last_mut() {
            Some((count, same)) if *same == state => *count += n,
            _ => runs.push((n, state)),
        }
    }
    Some(runs)
}

// Sabotage for the tests: lose the last change of rules.
#[cfg(test)]
thread_local! {
    pub(super) static LOSE_LAST_CHANGE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The instructions that give `runs` at `calls`, from the CIE's rules.
pub(super) fn program(
    initial: State,
    runs: &[(usize, State)],
    calls: &[(u64, u64)],
) -> Option<Vec<u8>> {
    #[cfg(test)]
    let runs = &runs[..runs.len() - usize::from(LOSE_LAST_CHANGE.get())];
    let mut out = vec![];
    let (mut prev, mut pc, mut at) = (&initial, 0, 0);
    for (count, state) in runs {
        if at > 0 {
            // Cover the whole call, including a linker relaxation that moves
            // the return address back by a byte.
            let start = calls[at].0;
            advance(&mut out, (start - pc).try_into().ok()?);
            pc = start;
        }
        state.emit(prev, &mut out);
        prev = state;
        at += count;
    }
    Some(out)
}
