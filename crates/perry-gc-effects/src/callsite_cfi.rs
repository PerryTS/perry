//! Synchronous unwind tables for Perry's x86-64 ELF objects. Work before
//! linking, while code and LSDA addresses are still relocations. Section
//! contents shrink in their original slots so archive member offsets, the
//! symbol index and unrelated sections never move.
mod rows;

use gimli::{BaseAddresses, CieOrFde, EhFrame, Format, UnwindContext, UnwindSection};
use object::{
    elf, pod, read::elf::ElfFile64, LittleEndian as Le, Object, ObjectSection, ObjectSymbol,
    SymbolIndex,
};
use std::collections::BTreeMap;

type File<'a> = ElfFile64<'a, Le>;
type Rela = elf::Rela64<Le>;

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

fn function<'a>(file: &File<'a>, pc: &Rela, len: u64) -> Option<&'a [u8]> {
    if pc.r_type(Le, false) != elf::R_X86_64_PC32 {
        return None;
    }
    let symbol = file
        .symbol_by_index(SymbolIndex(pc.r_sym(Le, false) as usize))
        .ok()?;
    let section = file.section_by_index(symbol.section_index()?).ok()?;
    if section.kind() != object::SectionKind::Text {
        return None;
    }
    let start = symbol.address().checked_add_signed(pc.r_addend.get(Le))?;
    section.data_range(start, len).ok()?
}

fn rewrite(file: &File<'_>) -> Option<[Patch; 2]> {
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
                let mut program = None;
                if fde.cie().fde_address_encoding()
                    == Some(gimli::DW_EH_PE_pcrel | gimli::DW_EH_PE_sdata4)
                    && record[16] < 128
                    && header <= record.len()
                    && let Some(pc) = here.first()
                    && pc.r_offset.get(Le) == (start + 8) as u64
                    && here
                        .iter()
                        .all(|r| r.r_offset.get(Le) < (start + header) as u64)
                    && let Some(code) = function(file, pc, fde.len())
                {
                    program = rows::program(code, &fde, &eh, &bases, &mut ctx);
                }
                match program {
                    Some(rows::Program::Leaf) => continue,
                    Some(rows::Program::Calls(ops)) if header + ops.len() <= record.len() => {
                        out.extend(&record[..header]);
                        out.extend(ops);
                        out.resize(out.len().next_multiple_of(4), gimli::DW_CFA_nop.0);
                        let len = (out.len() - dst - 4) as u32;
                        out[dst..dst + 4].copy_from_slice(&len.to_le_bytes());
                    }
                    _ => out.extend(record),
                }
                let delta = u32::try_from(dst + 4 - cie).ok()?;
                out[dst + 4..dst + 8].copy_from_slice(&delta.to_le_bytes());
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
    let Ok(file) = File::parse(&*obj) else {
        return false;
    };
    if file.architecture() != object::Architecture::X86_64
        || file.kind() != object::ObjectKind::Relocatable
    {
        return false;
    }
    let Some(patches) = rewrite(&file) else {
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
        for (off, len) in ranges {
            let member = bytes
                .get_mut(off as usize..(off + len) as usize)
                .ok_or_else(|| anyhow::anyhow!("invalid member range in {name}"))?;
            if compact_object(member) {
                changed += 1;
            }
        }
        if changed > 0 {
            let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
            tmp.write_all(&bytes)?;
            tmp.as_file()
                .set_permissions(entry.metadata()?.permissions())?;
            tmp.persist(entry.path())?;
            eprintln!("[callsite-cfi] {name}: {changed} objects");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
