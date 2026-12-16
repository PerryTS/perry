//! Synchronous unwind tables for Perry's x86-64 ELF objects. Work before
//! linking, while code and LSDA addresses are still relocations. Section
//! contents shrink in their original slots so archive member offsets, the
//! symbol index and unrelated sections never move.
//!
//! A dropped FDE the walk needs is a root the collector never visits, so a
//! record changes only on evidence: every relocation in the function sits on
//! an operand the decoder found, and the new record, read back, gives the
//! original rules at every call. Otherwise the original record stays.
mod rows;

use gimli::{BaseAddresses, CieOrFde, EhFrame, Format, UnwindContext, UnwindSection};
use object::{
    elf, pod, read::elf::ElfFile64, LittleEndian as Le, Object, ObjectSection, ObjectSymbol,
    SectionKind, SymbolIndex, SymbolKind,
};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

type File<'a> = ElfFile64<'a, Le>;
type Rela = elf::Rela64<Le>;

/// Functions that kept their original record, by the evidence that failed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// A relocation is not on an operand of a decoded instruction, or a
    /// reference to code is not on a branch or an address computation.
    pub relocation: usize,
    /// The new record read back differently from the original.
    pub readback: usize,
}

/// Whether objects for `target` may be compacted: only where the collector
/// aborts on a frame without an FDE (`gc/roots/stack_maps_frame_walk.rs`,
/// x86-64 glibc Linux). Elsewhere the system unwinder ends the walk there
/// without a word.
pub fn applies_to(target: &str) -> bool {
    target.starts_with("x86_64-") && target.ends_with("-linux-gnu")
}

struct Patch {
    start: usize,
    size_field: usize,
    bytes: Vec<u8>,
}

impl Patch {
    fn new<'a>(file: &File<'a>, section: &impl ObjectSection<'a>, bytes: Vec<u8>) -> Option<Self> {
        let header = file.elf_header();
        let stride = header.e_shentsize.get(Le) as usize;
        let size_field = header.e_shoff.get(Le) as usize
            + section.index().0 * stride
            + std::mem::offset_of!(elf::SectionHeader64<Le>, sh_size);
        let (start, size) = section.file_range()?;
        (bytes.len() <= size as usize).then_some(Self {
            start: start as usize,
            size_field,
            bytes,
        })
    }

    fn apply(self, obj: &mut [u8]) {
        let len = self.bytes.len();
        obj[self.start..self.start + len].copy_from_slice(&self.bytes);
        obj[self.size_field..self.size_field + 8].copy_from_slice(&(len as u64).to_le_bytes());
    }
}

/// The relocations of every section in ascending order (gas writes some out
/// of order), by section index. `None`: not one RELA table, so nothing can be
/// said about its code.
type Relocations<'a> = HashMap<usize, Option<Cow<'a, [Rela]>>>;

fn relocations<'a>(file: &File<'a>) -> Relocations<'a> {
    let mut out = Relocations::new();
    for section in file.sections() {
        let hdr = section.elf_section_header();
        let kind = hdr.sh_type.get(Le);
        if !matches!(kind, elf::SHT_RELA | elf::SHT_REL | elf::SHT_CREL) {
            continue;
        }
        let table = || {
            let raw = section.data().ok()?;
            let (relocs, rest) =
                pod::slice_from_bytes::<Rela>(raw, raw.len() / size_of::<Rela>()).ok()?;
            if kind != elf::SHT_RELA
                || hdr.sh_entsize.get(Le) as usize != size_of::<Rela>()
                || !rest.is_empty()
            {
                return None;
            }
            let mut relocs = Cow::Borrowed(relocs);
            if !relocs.is_sorted_by_key(|r| r.r_offset.get(Le)) {
                relocs.to_mut().sort_by_key(|r| r.r_offset.get(Le));
            }
            Some(relocs)
        };
        out.entry(hdr.sh_info.get(Le) as usize)
            .and_modify(|seen| *seen = None)
            .or_insert_with(table);
    }
    out
}

/// The code an FDE describes and the relocations inside it.
struct Function<'a, 'r> {
    code: &'a [u8],
    start: u64,
    relocs: &'r [Rela],
}

fn function<'a, 'r>(
    file: &File<'a>,
    relocs: &'r Relocations<'a>,
    pc: &Rela,
    len: u64,
    kept: &mut Kept,
) -> Option<Function<'a, 'r>> {
    if pc.r_type(Le, false) != elf::R_X86_64_PC32 {
        return None;
    }
    let symbol = file
        .symbol_by_index(SymbolIndex(pc.r_sym(Le, false) as usize))
        .ok()?;
    let section = file.section_by_index(symbol.section_index()?).ok()?;
    if section.kind() != SectionKind::Text {
        return None;
    }
    let start = symbol.address().checked_add_signed(pc.r_addend.get(Le))?;
    let relocs = match relocs.get(&section.index().0) {
        Some(Some(table)) => table,
        Some(None) => {
            kept.relocation += 1;
            return None;
        }
        None => &[][..],
    };
    let from = relocs.partition_point(|r| r.r_offset.get(Le) < start);
    let to = relocs.partition_point(|r| r.r_offset.get(Le) < start + len);
    Some(Function {
        code: section.data_range(start, len).ok()??,
        start,
        relocs: &relocs[from..to],
    })
}

/// What a relocation in code says about the instruction it patches.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    /// Nothing is patched.
    Nothing,
    /// Through the PLT: the operand of a call or jump.
    Branch,
    /// PC-relative to code: a call, a jump or the function's address.
    Code,
    /// Any operand.
    Any,
}

fn target(file: &File<'_>, r: &Rela) -> Target {
    match r.r_type(Le, false) {
        elf::R_X86_64_NONE => Target::Nothing,
        elf::R_X86_64_PLT32 => Target::Branch,
        elf::R_X86_64_PC32 => {
            let code = file
                .symbol_by_index(SymbolIndex(r.r_sym(Le, false) as usize))
                .is_ok_and(|symbol| {
                    symbol.kind() == SymbolKind::Text
                        || symbol
                            .section_index()
                            .and_then(|i| file.section_by_index(i).ok())
                            .is_some_and(|s| s.kind() == SectionKind::Text)
                });
            if code {
                Target::Code
            } else {
                Target::Any
            }
        }
        _ => Target::Any,
    }
}

fn rewrite(file: &File<'_>, kept: &mut Kept) -> Option<[Patch; 2]> {
    let frame = file.section_by_name(".eh_frame")?;
    let rela = file.section_by_name(".rela.eh_frame")?;
    let hdr = rela.elf_section_header();
    if hdr.sh_type.get(Le) != elf::SHT_RELA
        || hdr.sh_info.get(Le) as usize != frame.index().0
        || hdr.sh_entsize.get(Le) as usize != size_of::<Rela>()
        || file
            .symbols()
            .any(|sym| sym.section_index() == Some(frame.index()))
    {
        return None;
    }
    let bytes = frame.data().ok()?;
    let raw = rela.data().ok()?;
    let (mut relocs, rest) =
        pod::slice_from_bytes::<Rela>(raw, raw.len() / size_of::<Rela>()).ok()?;
    if !rest.is_empty() || !relocs.is_sorted_by_key(|r| r.r_offset.get(Le)) {
        return None;
    }
    let mut eh = EhFrame::new(bytes, gimli::LittleEndian);
    eh.set_address_size(8);
    let bases = BaseAddresses::default().set_eh_frame(0);
    let mut entries = eh.entries(&bases);
    let mut ctx = UnwindContext::new();
    let code_relocs = relocations(file);
    let mut cies = BTreeMap::new();
    let mut out = Vec::with_capacity(bytes.len());
    let mut moved = Vec::with_capacity(relocs.len());
    let mut end = 0;
    while let Some(entry) = entries.next().ok()? {
        let dst = out.len();
        let start = end;
        let (offset, len) = match &entry {
            CieOrFde::Cie(c) => (c.offset(), c.entry_len()),
            CieOrFde::Fde(f) => (f.offset(), f.entry_len()),
        };
        if offset != start {
            return None;
        }
        end = start.checked_add(4 + len)?;
        let record = bytes.get(start..end)?;
        let count = relocs.partition_point(|r| r.r_offset.get(Le) < end as u64);
        let (here, tail) = relocs.split_at(count);
        relocs = tail;
        match entry {
            CieOrFde::Cie(cie) => {
                if cie.encoding().format != Format::Dwarf32 {
                    return None;
                }
                cies.insert(start, dst);
                out.extend(record);
            }
            CieOrFde::Fde(partial) => {
                let cie = *cies.get(&partial.cie_offset().0)?;
                let fde = partial.parse(EhFrame::cie_from_offset).ok()?;
                // z augmentation, PC-relative sdata4 location and range.
                // Relocations in the instruction stream would need separate
                // translation. LLVM emits only the PC and optional LSDA.
                let header = 17 + usize::from(*record.get(16)?);
                let calls = if fde.cie().fde_address_encoding()
                    == Some(gimli::DW_EH_PE_pcrel | gimli::DW_EH_PE_sdata4)
                    && record[16] < 128
                    && header <= record.len()
                    && let Some(pc) = here.first()
                    && pc.r_offset.get(Le) == (start + 8) as u64
                    && here
                        .iter()
                        .all(|r| r.r_offset.get(Le) < (start + header) as u64)
                    && let Some(body) = function(file, &code_relocs, pc, fde.len(), kept)
                {
                    let patched = body
                        .relocs
                        .iter()
                        .map(|r| (r.r_offset.get(Le) - body.start, target(file, r)));
                    rows::calls(body.code, patched, &mut kept.relocation)
                } else {
                    None
                };
                let delta = u32::try_from(dst + 4 - cie).ok()?.to_le_bytes();
                let mut done = false;
                if let Some(calls) = calls
                    && let Some(initial) = rows::State::initial(&fde, &eh, &bases)
                {
                    if calls.is_empty() {
                        if fde.lsda().is_none() {
                            continue;
                        }
                    } else if let Some(runs) = rows::sample(&fde, &eh, &bases, &mut ctx, &calls)
                        && let Some(ops) = rows::program(initial, &runs, &calls)
                        && header + ops.len() <= record.len()
                    {
                        out.extend(&record[..header]);
                        out.extend(ops);
                        out.resize(out.len().next_multiple_of(4), gimli::DW_CFA_nop.0);
                        let len = (out.len() - dst - 4) as u32;
                        out[dst..dst + 4].copy_from_slice(&len.to_le_bytes());
                        out[dst + 4..dst + 8].copy_from_slice(&delta);
                        // Read the bytes just written as an unwinder would.
                        let mut new = EhFrame::new(&out, gimli::LittleEndian);
                        new.set_address_size(8);
                        done = new
                            .fde_from_offset(&bases, dst.into(), EhFrame::cie_from_offset)
                            .is_ok_and(|f| {
                                f.entry_len() == len as usize
                                    && f.len() == fde.len()
                                    && f.lsda().is_some() == fde.lsda().is_some()
                                    && rows::sample(&f, &new, &bases, &mut ctx, &calls)
                                        .is_some_and(|read| read == runs)
                            });
                        if !done {
                            kept.readback += 1;
                            out.truncate(dst);
                        }
                    }
                }
                if !done {
                    out.extend(record);
                    out[dst + 4..dst + 8].copy_from_slice(&delta);
                }
            }
        }
        for mut r in here.iter().copied() {
            r.r_offset
                .set(Le, r.r_offset.get(Le) - start as u64 + dst as u64);
            moved.push(r);
        }
    }
    if !relocs.is_empty() || !bytes[end..].iter().all(|&b| b == 0) {
        return None;
    }
    out.extend(&bytes[end..]);
    if out == bytes {
        return None;
    }
    Some([
        Patch::new(file, &frame, out)?,
        Patch::new(file, &rela, pod::bytes_of_slice(&moved).to_vec())?,
    ])
}

/// Return whether this object changed. Unsupported formats stay byte-identical.
pub fn compact_object(obj: &mut [u8]) -> bool {
    compact_counted(obj, &mut Kept::default())
}

/// [`compact_object`], counting the functions whose evidence failed.
pub fn compact_counted(obj: &mut [u8], kept: &mut Kept) -> bool {
    let Ok(file) = File::parse(&*obj) else {
        return false;
    };
    if file.architecture() != object::Architecture::X86_64
        || file.kind() != object::ObjectKind::Relocatable
    {
        return false;
    }
    let Some(patches) = rewrite(&file, kept) else {
        return false;
    };
    for patch in patches {
        patch.apply(obj);
    }
    true
}

/// Run before computing sidecar keys. Replacing the archive breaks Cargo's
/// hard link to its build artifact without altering that artifact.
#[cfg(feature = "analyzer")]
pub fn compact_archives(dir: &std::path::Path) -> anyhow::Result<()> {
    use object::read::archive::ArchiveFile;
    use std::{fs, io::Write};
    // `<target-dir>/<triple>/<profile>` for a cross build, else the host's.
    let triple = dir.parent().and_then(|d| d.file_name()?.to_str());
    if !match triple.filter(|t| t.starts_with("x86_64-")) {
        Some(triple) => applies_to(triple),
        None => cfg!(all(
            target_arch = "x86_64",
            target_os = "linux",
            target_env = "gnu"
        )),
    } {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("libperry_") || !name.ends_with(".a") || !entry.file_type()?.is_file()
        {
            continue;
        }
        let mut bytes = fs::read(entry.path())?;
        let Ok(ar) = ArchiveFile::parse(&*bytes) else {
            continue;
        };
        if ar.is_thin() {
            continue;
        }
        let ranges = ar
            .members()
            .map(|m| m.map(|m| m.file_range()))
            .collect::<Result<Vec<_>, _>>()?;
        let mut changed = 0;
        let mut kept = Kept::default();
        for (off, len) in ranges {
            let member = bytes
                .get_mut(off as usize..(off + len) as usize)
                .ok_or_else(|| anyhow::anyhow!("invalid member range in {name}"))?;
            if compact_counted(member, &mut kept) {
                changed += 1;
            }
        }
        if changed > 0 {
            let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
            tmp.write_all(&bytes)?;
            tmp.as_file()
                .set_permissions(entry.metadata()?.permissions())?;
            tmp.persist(entry.path())?;
            eprintln!(
                "[callsite-cfi] {name}: {changed} objects; original FDE kept for {} functions \
                 with an unexplained relocation, {} that read back differently",
                kept.relocation, kept.readback
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
