//! Read archives directly; only instruction decoding crosses the LLVM C API.
use crate::graph::{Graph, Node, temp_label};
use crate::instructions::{Arch, Format, Insn, analyze_node};
use anyhow::{Context, Result, bail};
use llvm_sys::{disassembler::*, target::*};
use object::{Object, ObjectSection, ObjectSymbol, RelocationFlags, RelocationTarget, SectionKind};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::{CStr, CString},
    path::PathBuf,
    sync::Once,
};

struct Disassembler {
    ctx: LLVMDisasmContextRef,
    branch: Box<std::cell::Cell<Option<u64>>>,
}
extern "C" fn branch_target(
    info: *mut std::ffi::c_void,
    value: u64,
    reference_type: *mut u64,
    _pc: u64,
    _name: *mut *const std::ffi::c_char,
) -> *const std::ffi::c_char {
    // MC's symbolizer supplies the decoded absolute target before printing
    // the PC-relative operand. The C printer otherwise prints the displacement,
    // unlike llvm-objdump. Retain it for the same CFG addresses as objdump.
    unsafe {
        if *reference_type == LLVMDisassembler_ReferenceType_In_Branch {
            (*(info as *const std::cell::Cell<Option<u64>>)).set(Some(value));
        }
        *reference_type = LLVMDisassembler_ReferenceType_InOut_None;
        if !_name.is_null() {
            *_name = std::ptr::null();
        }
    }
    std::ptr::null()
}
impl Disassembler {
    fn new(arch: Arch) -> Result<Self> {
        static INIT: Once = Once::new();
        // LLVM target registration is process-global, and is run once before
        // creating contexts. Each context is confined to its owning thread.
        INIT.call_once(|| unsafe {
            LLVMInitializeX86TargetInfo();
            LLVMInitializeX86TargetMC();
            LLVMInitializeX86Disassembler();
            LLVMInitializeX86AsmPrinter();
            LLVMInitializeAArch64TargetInfo();
            LLVMInitializeAArch64TargetMC();
            LLVMInitializeAArch64Disassembler();
            LLVMInitializeAArch64AsmPrinter();
        });
        let triple = CString::new(if arch == Arch::X86 {
            "x86_64-unknown-linux-gnu"
        } else {
            "aarch64-unknown-linux-gnu"
        })?;
        let branch = Box::new(std::cell::Cell::new(None::<u64>));
        let info = branch.as_ref() as *const _ as *mut std::ffi::c_void;
        let ctx = unsafe { LLVMCreateDisasm(triple.as_ptr(), info, 0, None, Some(branch_target)) };
        if ctx.is_null() {
            bail!("LLVM 22 cannot create disassembler");
        }
        unsafe {
            LLVMSetDisasmOptions(ctx, LLVMDisassembler_Option_PrintImmHex);
        }
        Ok(Self { ctx, branch })
    }
    fn instruction(&self, bytes: &[u8], addr: u64) -> (usize, Insn) {
        self.branch.set(None);
        let mut out: [std::ffi::c_char; 1024] = [0; 1024];
        // LLVM does not write to Bytes (the C API predates const correctness).
        // The output is NUL-terminated in the fixed-size buffer.
        let len = unsafe {
            LLVMDisasmInstruction(
                self.ctx,
                bytes.as_ptr() as *mut u8,
                bytes.len() as u64,
                addr,
                out.as_mut_ptr(),
                out.len(),
            )
        };
        let text = unsafe { CStr::from_ptr(out.as_ptr()) }.to_string_lossy();
        let mut ins = Insn::new(addr, &text);
        if let Some(target) = self.branch.get() {
            if let Some((head, _)) = ins.ops.rsplit_once(',') {
                ins.ops = format!("{head}, {target:#x}");
            } else {
                ins.ops = format!("{target:#x}");
            }
        }
        (len, ins)
    }
}
impl Drop for Disassembler {
    fn drop(&mut self) {
        unsafe {
            LLVMDisasmDispose(self.ctx);
        }
    }
}

fn reloc_type(flags: RelocationFlags, arch: Arch) -> String {
    // Relocation numbers belong to an architecture as well as a file format.
    // Only these categories distinguish data from GOT/TLVP pointer loads in
    // the compatibility proof; every other relocation still names its target.
    match (flags, arch) {
        (RelocationFlags::Elf { r_type }, Arch::X86) => match r_type {
            object::elf::R_X86_64_GOTPCREL => "GOTPCREL",
            object::elf::R_X86_64_GOTPCRELX => "GOTPCRELX",
            object::elf::R_X86_64_REX_GOTPCRELX => "REX_GOTPCRELX",
            _ => "other",
        },
        (RelocationFlags::Elf { r_type }, Arch::Arm64) => match r_type {
            object::elf::R_AARCH64_ADR_GOT_PAGE => "ADR_GOT_PAGE",
            object::elf::R_AARCH64_LD64_GOT_LO12_NC => "LD64_GOT_LO12_NC",
            _ => "other",
        },
        (
            RelocationFlags::MachO {
                r_type: object::macho::X86_64_RELOC_GOT_LOAD,
                ..
            },
            Arch::X86,
        ) => "GOT_LOAD",
        (RelocationFlags::MachO { r_type, .. }, Arch::Arm64) => match r_type {
            object::macho::ARM64_RELOC_GOT_LOAD_PAGE21 => "GOT_LOAD_PAGE21",
            object::macho::ARM64_RELOC_GOT_LOAD_PAGEOFF12 => "GOT_LOAD_PAGEOFF12",
            object::macho::ARM64_RELOC_TLVP_LOAD_PAGE21 => "TLVP_LOAD_PAGE21",
            object::macho::ARM64_RELOC_TLVP_LOAD_PAGEOFF12 => "TLVP_LOAD_PAGEOFF12",
            _ => "other",
        },
        _ => "other",
    }
    .into()
}

struct SectionTask<'a> {
    obj: std::sync::Arc<str>,
    sec: std::sync::Arc<str>,
    base: u64,
    data: &'a [u8],
    arch: Arch,
    fmt: Format,
    labels: BTreeMap<u64, Vec<String>>,
    relocs: Vec<(u64, String, String)>,
    /// Relocation address -> the jump table entries it addresses (section
    /// addresses), from [`jump_table`].
    tables: HashMap<u64, Vec<u64>>,
}
/// Per non-text section of an ELF x86-64 object, its `R_X86_64_PC32`
/// relocations into a section: `(offset, target section, addend)`, by offset.
type Pc32 = HashMap<object::SectionIndex, Vec<(u64, object::SectionIndex, i64)>>;
fn pc32_target(
    file: &object::File<'_>,
    reloc: &object::Relocation,
) -> Option<object::SectionIndex> {
    if !matches!(reloc.flags(), RelocationFlags::Elf { r_type } if r_type == object::elf::R_X86_64_PC32)
    {
        return None;
    }
    match reloc.target() {
        RelocationTarget::Section(i) => Some(i),
        RelocationTarget::Symbol(i) => {
            let s = file.symbol_by_index(i).ok()?;
            (s.kind() == object::SymbolKind::Section)
                .then(|| s.section_index())
                .flatten()
        }
        _ => None,
    }
}
fn pc32_entries(file: &object::File<'_>) -> Result<Pc32> {
    let mut out: Pc32 = HashMap::new();
    for section in file.sections() {
        if section.kind() == SectionKind::Text {
            continue;
        }
        for (offset, reloc) in section.relocations() {
            if let Some(t) = pc32_target(file, &reloc) {
                out.entry(section.index())
                    .or_default()
                    .push((offset, t, reloc.addend()));
            }
        }
    }
    for v in out.values_mut() {
        v.sort_by_key(|e| e.0);
    }
    Ok(out)
}
/// The targets (offsets in `text`) of the jump table a rip-relative
/// `R_X86_64_PC32` relocation of section `text` addresses: the table starts at
/// the relocation's addend + 4 (its rel32 field ends the instruction, which
/// `parse_section` checks), and each entry is a `.long target - table`, i.e. a
/// PC32 relocation into `text` whose addend minus its distance from the table
/// start is the target. Entries are taken while they are contiguous and point
/// into `text`; a following table of the same switch section adds targets,
/// which only adds edges. `None` when the first entry is not such a one.
fn jump_table(
    file: &object::File<'_>,
    pc32: &Pc32,
    text: object::SectionIndex,
    text_len: usize,
    reloc: &object::Relocation,
) -> Option<Vec<u64>> {
    let table_sec = pc32_target(file, reloc)?;
    let entries = pc32.get(&table_sec)?;
    let start = u64::try_from(reloc.addend().checked_add(4)?).ok()?;
    let first = entries.partition_point(|e| e.0 < start);
    let mut targets = Vec::new();
    for (k, &(off, sec, addend)) in entries[first..].iter().enumerate() {
        if off != start + 4 * k as u64 || sec != text {
            break;
        }
        let target = addend.checked_sub(i64::try_from(off - start).ok()?)?;
        match u64::try_from(target) {
            Ok(t) if (t as usize) < text_len => targets.push(t),
            _ => return None,
        }
    }
    (!targets.is_empty()).then_some(targets)
}
// LLVM can outline just the dispatch through x0, leaving the TLVP relocation
// at the caller. Only a direct BL to the unmodified two-instruction thunk
// qualifies. The caller still has to prove what x0 holds.
fn calls_x0_thunk(data: &[u8], site: u64, target: u64) -> bool {
    let Some(call) = data.get(site as usize..).and_then(|b| b.get(..4)) else {
        return false;
    };
    let Some(body) = data.get(target as usize..).and_then(|b| b.get(..8)) else {
        return false;
    };
    // bl +0 (no inline addend), ldr x8, [x0], br x8
    call == 0x94000000u32.to_le_bytes()
        && body[..4] == 0xf9400008u32.to_le_bytes()
        && body[4..] == 0xd61f0100u32.to_le_bytes()
}

fn parse_section(task: SectionTask<'_>, dis: &Disassembler) -> Vec<Node> {
    let SectionTask {
        obj: name,
        sec,
        base,
        data,
        arch,
        fmt,
        mut labels,
        relocs,
        tables,
    } = task;
    let mut nodes = Vec::new();
    let mut ri = 0;
    let mut off = 0;
    let mut insns = Vec::new();
    let mut current: Option<Node> = None;
    while off < data.len() {
        let addr = base + off as u64;
        if let Some(names) = labels.remove(&addr) {
            if let Some(n) = current
                .as_mut()
                .filter(|_| names.iter().all(|n| temp_label(n)))
            {
                n.names.extend(names.into_iter().map(|n| fmt.norm_owned(n)));
            } else {
                if let Some(mut n) = current.take() {
                    analyze_node(&mut n, &insns, arch);
                    nodes.push(n);
                }
                insns.clear();
                let mut n = Node::new(name.clone(), sec.clone(), addr, fmt);
                n.names = names.into_iter().map(|n| fmt.norm_owned(n)).collect();
                current = Some(n);
            }
        }
        let (len, mut ins) = dis.instruction(&data[off..], addr);
        let len = if len == 0 {
            if arch == Arch::Arm64 {
                4.min(data.len() - off)
            } else {
                1
            }
        } else {
            len
        };
        while ri < relocs.len() && relocs[ri].0 < addr {
            ri += 1;
        }
        while ri < relocs.len() && relocs[ri].0 < addr + len as u64 {
            ins.relocs
                .push((relocs[ri].1.clone(), relocs[ri].2.clone()));
            // A table addressed rip-relative: the rel32 field ends the
            // instruction, so the field's addend locates the table.
            if relocs[ri].0 + 4 == addr + len as u64 {
                if let Some(t) = tables.get(&relocs[ri].0) {
                    ins.jump_table = Some(t.clone());
                }
            }
            ri += 1;
        }
        if current.is_some() {
            insns.push(ins);
        }
        off += len;
    }
    // Symbols exactly at the section end have no disassembled label in
    // objdump (e.g. assembly unwind-range end markers). They are not nodes.
    for (addr, names) in labels {
        if addr >= base + data.len() as u64 {
            continue;
        }
        if let Some(n) = current
            .as_mut()
            .filter(|_| names.iter().all(|n| temp_label(n)))
        {
            n.names.extend(names.into_iter().map(|n| fmt.norm_owned(n)));
        } else {
            if let Some(mut n) = current.take() {
                analyze_node(&mut n, &insns, arch);
                nodes.push(n);
            }
            insns.clear();
            let mut n = Node::new(name.clone(), sec.clone(), addr, fmt);
            n.names = names.into_iter().map(|n| fmt.norm_owned(n)).collect();
            current = Some(n);
        }
    }
    if let Some(mut n) = current {
        analyze_node(&mut n, &insns, arch);
        nodes.push(n);
    }
    nodes
}
/// Decode independent sections on a bounded worker pool. Results are restored
/// to archive/section order before graph resolution, so first-definition and
/// witness ordering remain exactly the Python analyzer's.
fn decode_sections<'data>(
    produce: impl FnOnce(&std::sync::mpsc::SyncSender<Vec<(usize, SectionTask<'data>)>>) -> Result<()>,
) -> Result<Vec<Node>> {
    // Keep only a bounded number of sections' relocation strings alive while
    // the producer reads the archive. Large one-CGU objects otherwise require
    // the entire relocation listing alongside the completed graph.
    let (sender, receiver) = std::sync::mpsc::sync_channel::<Vec<(usize, SectionTask<'data>)>>(4);
    let queue = std::sync::Mutex::new(receiver);
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(8);
    let parts = std::thread::scope(|scope| -> Result<_> {
        let mut handles = Vec::new();
        for _ in 0..workers {
            let queue = &queue;
            handles.push(scope.spawn(move || -> Result<Vec<(usize, Vec<Node>)>> {
                let mut x86 = None;
                let mut arm = None;
                let mut out = Vec::new();
                let mut failed = None;
                loop {
                    let Ok(batch) = queue.lock().expect("section queue").recv() else {
                        break;
                    };
                    for (index, task) in batch {
                        // Drain on an initialization error so the producer cannot
                        // remain blocked on a full channel.
                        if failed.is_some() {
                            continue;
                        }
                        let slot = if task.arch == Arch::X86 {
                            &mut x86
                        } else {
                            &mut arm
                        };
                        if slot.is_none() {
                            match Disassembler::new(task.arch) {
                                Ok(dis) => *slot = Some(dis),
                                Err(e) => {
                                    failed = Some(e);
                                    continue;
                                }
                            }
                        }
                        out.push((index, parse_section(task, slot.as_ref().unwrap())));
                    }
                }
                if let Some(e) = failed {
                    Err(e)
                } else {
                    Ok(out)
                }
            }));
        }
        let produced = produce(&sender);
        drop(sender);
        let decoded = handles
            .into_iter()
            .map(|h| h.join().expect("archive decoder thread"))
            .collect::<Result<Vec<_>>>();
        produced?;
        decoded
    })?;
    let mut parts: Vec<_> = parts.into_iter().flatten().collect();
    parts.sort_unstable_by_key(|(i, _)| *i);
    Ok(parts.into_iter().flat_map(|(_, ns)| ns).collect())
}

pub fn build_graph(archives: &[PathBuf]) -> Result<Graph> {
    let mut nodes = Vec::new();
    let mut globals = HashSet::new();
    let mut held = Vec::new();
    for archive in archives {
        let bytes =
            std::fs::read(archive).with_context(|| format!("read {}", archive.display()))?;
        let ar = object::read::archive::ArchiveFile::parse(bytes.as_slice())
            .with_context(|| format!("parse archive {}", archive.display()))?;
        let decoded = decode_sections(|sender| {
            let mut index = 0;
            let mut batch = Vec::with_capacity(32);
            for member in ar.members() {
                let member = member?;
                let name: std::sync::Arc<str> =
                    String::from_utf8_lossy(member.name()).as_ref().into();
                let data = member.data(bytes.as_slice())?;
                if name.ends_with(".rmeta") || data.is_empty() {
                    continue;
                }
                if object::FileKind::parse(data) == Ok(object::FileKind::CoffImport) {
                    continue;
                }
                let file = object::File::parse(data)
                    .with_context(|| format!("{}({name})", archive.display()))?;
                let arch = match file.architecture() {
                    object::Architecture::X86_64 => Arch::X86,
                    object::Architecture::Aarch64 => Arch::Arm64,
                    a => bail!("unsupported architecture {a:?} in {name}"),
                };
                let fmt = match file.format() {
                    object::BinaryFormat::Elf => Format::Elf,
                    object::BinaryFormat::MachO => Format::MachO,
                    object::BinaryFormat::Coff => Format::Coff,
                    f => bail!("unsupported object format {f:?}"),
                };
                // COFF names every COMDAT section of a kind alike (`.rdata`,
                // `.text$mn`), so a relocation through a section symbol must
                // name the one section it points at, not every section that
                // shares the spelling. Joined by name, each object's `.rdata`
                // sections all reached one another and the held-data closure
                // grew to nodes x functions (hours and 14+ GB on the Windows
                // stdlib). ELF and Mach-O section names are already unique.
                let uniq = |idx: object::SectionIndex, nm: &str| -> String {
                    if fmt == Format::Coff {
                        format!("{nm}#{}", idx.0)
                    } else {
                        nm.to_owned()
                    }
                };
                // Index once: Rust's one-function-per-section objects otherwise
                // turn a section-by-symbol scan into quadratic archive parsing.
                let mut symbols: HashMap<object::SectionIndex, BTreeMap<u64, Vec<String>>> =
                    HashMap::new();
                // Mach-O: the addresses of `.alt_entry` symbols (no atom starts there).
                let mut alt_entries: HashSet<u64> = HashSet::new();
                let atoms_by_symbol = fmt == Format::MachO && subsections_via_symbols(data);
                for symbol in file.symbols() {
                    let sym = symbol.name()?;
                    if !symbol.is_undefined() && (symbol.is_global() || symbol.is_weak()) {
                        globals.insert((name.clone(), fmt.norm(sym)));
                    }
                    let Some(section) = symbol.section_index() else {
                        continue;
                    };
                    if let object::SymbolFlags::MachO { n_desc, .. } = symbol.flags() {
                        if n_desc.0 & object::macho::N_ALT_ENTRY.0 != 0 {
                            alt_entries.insert(symbol.address());
                        }
                    }
                    if sym.is_empty()
                        || symbol.kind() == object::SymbolKind::Section && fmt != Format::Coff
                    {
                        continue;
                    }
                    if sym == "$d"
                        || sym.starts_with("$d.")
                        || sym == "$x"
                        || sym.starts_with("$x.")
                    {
                        continue;
                    }
                    symbols
                        .entry(section)
                        .or_default()
                        .entry(symbol.address())
                        .or_default()
                        .push(if symbol.kind() == object::SymbolKind::Section {
                            uniq(section, sym)
                        } else {
                            sym.to_owned()
                        });
                }
                let pc32 = if fmt == Format::Elf && arch == Arch::X86 {
                    pc32_entries(&file)?
                } else {
                    HashMap::new()
                };
                for section in file.sections() {
                    if data_holds_addresses(
                        section.kind(),
                        fmt == Format::Elf,
                        section.name().unwrap_or(""),
                    ) {
                        // The addresses a data section holds (a vtable, a
                        // static table, a function-info record).
                        let mut targets = Vec::new();
                        for (offset, reloc) in section.relocations() {
                            let target = match reloc.target() {
                                RelocationTarget::Symbol(i) => {
                                    let s = file.symbol_by_index(i)?;
                                    if s.kind() == object::SymbolKind::Section {
                                        s.section_index()
                                            .and_then(|i| {
                                                let n = file.section_by_index(i).ok()?;
                                                n.name().ok().map(|n| uniq(i, n))
                                            })
                                            .unwrap_or_default()
                                    } else {
                                        fmt.norm(s.name()?)
                                    }
                                }
                                RelocationTarget::Section(i) => {
                                    uniq(i, file.section_by_index(i)?.name()?)
                                }
                                _ => continue,
                            };
                            targets.push((section.address() + offset, target));
                        }
                        let section_name = uniq(section.index(), section.name()?);
                        let labels = symbols.get(&section.index());
                        held.extend(
                            data_atoms(
                                fmt,
                                atoms_by_symbol,
                                section_name,
                                labels,
                                &alt_entries,
                                targets,
                            )
                            .into_iter()
                            .map(|(names, targets)| {
                                crate::graph::DataSection {
                                    obj: name.clone(),
                                    names,
                                    targets,
                                }
                            }),
                        );
                        continue;
                    }
                    if section.kind() != SectionKind::Text {
                        continue;
                    }
                    let data = section.data()?;
                    if data.is_empty() {
                        continue;
                    }
                    let sec = if fmt == Format::MachO {
                        format!(
                            "{},{}",
                            section.segment_name()?.unwrap_or(""),
                            section.name()?
                        )
                    } else {
                        uniq(section.index(), section.name()?)
                    };
                    let base = section.address();
                    let mut labels = symbols.remove(&section.index()).unwrap_or_default();
                    if labels.is_empty() {
                        labels.insert(base, vec![uniq(section.index(), section.name()?)]);
                    }
                    let mut relocs = Vec::new();
                    let mut tables = HashMap::new();
                    let mut thunks = HashMap::new();
                    for (offset, reloc) in section.relocations() {
                        if let Some(t) =
                            jump_table(&file, &pc32, section.index(), data.len(), &reloc)
                        {
                            tables.insert(
                                base + offset,
                                t.into_iter().map(|a| base + a).collect::<Vec<_>>(),
                            );
                        }
                        let target = match reloc.target() {
                            RelocationTarget::Symbol(i) => {
                                let s = file.symbol_by_index(i)?;
                                if arch == Arch::Arm64
                                    && matches!(
                                        reloc.flags(),
                                        RelocationFlags::MachO {
                                            r_type: object::macho::ARM64_RELOC_BRANCH26,
                                            ..
                                        }
                                    )
                                    && s.is_local()
                                    && s.section_index() == Some(section.index())
                                    && reloc.addend() == 0
                                    && s.address()
                                        .checked_sub(base)
                                        .is_some_and(|target| calls_x0_thunk(data, offset, target))
                                {
                                    thunks.insert(base + offset, s.address());
                                }
                                if s.kind() == object::SymbolKind::Section {
                                    s.section_index()
                                        .and_then(|i| {
                                            let n = file.section_by_index(i).ok()?;
                                            n.name().ok().map(|n| uniq(i, n))
                                        })
                                        .unwrap_or_else(|| s.name().unwrap_or("").to_owned())
                                } else {
                                    s.name()?.to_owned()
                                }
                            }
                            RelocationTarget::Section(i) => {
                                uniq(i, file.section_by_index(i)?.name()?)
                            }
                            _ => continue,
                        };
                        relocs.push((base + offset, reloc_type(reloc.flags(), arch), target));
                    }
                    relocs.sort_by_key(|r| r.0);
                    for (site, target) in thunks {
                        let i = relocs.partition_point(|r| r.0 < site);
                        let j = relocs.partition_point(|r| r.0 < target);
                        if relocs.get(i + 1).is_none_or(|r| r.0 >= site + 4)
                            && relocs.get(j).is_none_or(|r| r.0 >= target + 8)
                        {
                            relocs[i].1 = "BRANCH26_X0_THUNK".into();
                        }
                    }
                    batch.push((
                        index,
                        SectionTask {
                            obj: name.clone(),
                            sec: sec.into(),
                            base,
                            data,
                            arch,
                            fmt,
                            labels,
                            relocs,
                            tables,
                        },
                    ));
                    index += 1;
                    if batch.len() == 32 {
                        sender
                            .send(std::mem::replace(&mut batch, Vec::with_capacity(32)))
                            .map_err(|_| anyhow::anyhow!("archive decoder stopped"))?;
                    }
                }
            }
            if !batch.is_empty() {
                sender
                    .send(batch)
                    .map_err(|_| anyhow::anyhow!("archive decoder stopped"))?;
            }
            Ok(())
        })?;
        nodes.extend(decoded);
    }
    Graph::new(nodes, globals, held)
}

/// Whether a relocation in this section is an address the program's data
/// holds. Unwind tables, exception tables and debug sections name every
/// function without holding a callable address.
/// Whether a Mach-O object's sections divide into atoms at their symbols
/// (`MH_SUBSECTIONS_VIA_SYMBOLS`, set by LLVM on every object it writes).
fn subsections_via_symbols(data: &[u8]) -> bool {
    use object::Endianness;
    use object::macho::{MachHeader32, MachHeader64};
    use object::read::macho::MachHeader;
    let flags = match object::FileKind::parse(data) {
        Ok(object::FileKind::MachO64) => MachHeader64::<Endianness>::parse(data, 0)
            .ok()
            .and_then(|h| Some(h.flags(h.endian().ok()?))),
        Ok(object::FileKind::MachO32) => MachHeader32::<Endianness>::parse(data, 0)
            .ok()
            .and_then(|h| Some(h.flags(h.endian().ok()?))),
        _ => None,
    };
    flags.is_some_and(|f| f.0 & object::macho::MH_SUBSECTIONS_VIA_SYMBOLS.0 != 0)
}

/// A Mach-O symbol no atom starts at: an assembler temporary (`ltmpN` marks
/// a section's start for relocations that address `section + addend`).
fn macho_temp(name: &str) -> bool {
    name.starts_with("ltmp") || name.starts_with('L')
}

/// The held-data entries of one data section: its names and the addresses
/// its relocations name, from `(address, target)` pairs.
///
/// ELF and COFF objects give each datum its own section. A Mach-O object has
/// one `__DATA,__const` for all of them; with `MH_SUBSECTIONS_VIA_SYMBOLS`
/// the linker cuts it into atoms at its symbols (not at temporaries or
/// `.alt_entry` symbols), and a relocation through a symbol names that
/// symbol's atom. The entries follow the atoms: read as one section, every
/// function address any constant of the object holds was held by each of
/// them (a function-info record reached every vtable and record body of
/// the runtime). A temporary names its section at an addend, so it names
/// every atom of it, as does the section's own name.
fn data_atoms(
    fmt: Format,
    atoms_by_symbol: bool,
    section_name: String,
    labels: Option<&BTreeMap<u64, Vec<String>>>,
    alt_entries: &HashSet<u64>,
    targets: Vec<(u64, String)>,
) -> Vec<(Vec<String>, Vec<String>)> {
    if targets.is_empty() {
        return Vec::new();
    }
    let all_labels = || labels.into_iter().flat_map(|l| l.values().flatten());
    if !atoms_by_symbol {
        let mut names = vec![section_name];
        names.extend(all_labels().map(|s| fmt.norm(s)));
        return vec![(names, targets.into_iter().map(|(_, t)| t).collect())];
    }
    let mut shared = vec![section_name];
    shared.extend(all_labels().filter(|s| macho_temp(s)).map(|s| fmt.norm(s)));
    // Atom start -> its symbols; `alt_entries` join the atom they sit in.
    let mut atoms: BTreeMap<u64, Vec<String>> = BTreeMap::new();
    let mut inner: Vec<(u64, &String)> = Vec::new();
    for (&addr, names) in labels.into_iter().flatten() {
        for s in names.iter().filter(|s| !macho_temp(s)) {
            if alt_entries.contains(&addr) {
                inner.push((addr, s));
            } else {
                atoms.entry(addr).or_default().push(fmt.norm(s));
            }
        }
    }
    let atom_of = |addr: u64| atoms.range(..=addr).next_back().map(|(&a, _)| a);
    let mut extra: BTreeMap<Option<u64>, Vec<String>> = BTreeMap::new();
    for (addr, s) in inner {
        extra.entry(atom_of(addr)).or_default().push(fmt.norm(s));
    }
    // `None`: relocations ahead of the section's first symbol.
    let mut held: BTreeMap<Option<u64>, Vec<String>> = BTreeMap::new();
    for (addr, t) in targets {
        held.entry(atom_of(addr)).or_default().push(t);
    }
    held.into_iter()
        .map(|(atom, targets)| {
            let mut names = shared.clone();
            if let Some(a) = atom {
                names.extend(atoms[&a].iter().cloned());
            }
            names.extend(extra.get(&atom).into_iter().flatten().cloned());
            (names, targets)
        })
        .collect()
}

fn data_holds_addresses(kind: SectionKind, elf: bool, name: &str) -> bool {
    let data = match kind {
        SectionKind::Data
        | SectionKind::ReadOnlyData
        | SectionKind::ReadOnlyDataWithRel
        | SectionKind::Tls => true,
        // `.init_array` and its kin: ELF section types `SectionKind` does not name.
        SectionKind::Unknown if elf => name.contains("_array"),
        _ => false,
    };
    data && !["eh_frame", "except_tab", "unwind", "debug", "llvm", "note"]
        .iter()
        .any(|part| name.contains(part))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn llvm_branch_operands() {
        let d = Disassembler::new(Arch::X86).unwrap();
        let (_, branch) = d.instruction(&[0x75, 0x10], 16);
        assert_eq!(branch.ops, "0x22");
        let (_, load) = d.instruction(&[0x48, 0x8b, 0x05, 0, 0, 0, 0], 32);
        assert_eq!(load.ops, "(%rip), %rax");
        let (_, indirect) = d.instruction(&[0xff, 0xd0], 48);
        assert_eq!(indirect.ops, "*%rax");
        let a = Disassembler::new(Arch::Arm64).unwrap();
        let (_, branch) = a.instruction(&[0x04, 0x00, 0x00, 0x14], 32);
        assert_eq!(branch.ops, "0x30");
    }
    #[test]
    fn outlined_dispatch_requires_the_exact_load_and_branch() {
        let mut code = [0x94000000u32, 0xf9400008, 0xd61f0100].map(u32::to_le_bytes);
        assert!(calls_x0_thunk(code.as_flattened(), 0, 4));
        for i in 0..3 {
            code[i][0] ^= 1;
            assert!(!calls_x0_thunk(code.as_flattened(), 0, 4));
            code[i][0] ^= 1;
        }
        assert!(!calls_x0_thunk(code.as_flattened(), 0, 8));
    }
    #[test]
    fn section_end_symbols_are_not_disassembled_nodes() {
        let task = SectionTask {
            obj: "fixture.o".into(),
            sec: ".text".into(),
            base: 0,
            data: &[0xc3],
            arch: Arch::X86,
            fmt: Format::Coff,
            labels: BTreeMap::from([(0, vec!["body".into()]), (1, vec!["range_end".into()])]),
            relocs: Vec::new(),
            tables: HashMap::new(),
        };
        let nodes = parse_section(task, &Disassembler::new(Arch::X86).unwrap());
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].names, ["body"]);
    }
    #[test]
    fn relocation_numbers_are_architecture_specific() {
        let flags = RelocationFlags::MachO {
            r_type: object::macho::X86_64_RELOC_SUBTRACTOR,
            r_pcrel: false,
            r_length: 3,
        };
        assert_eq!(reloc_type(flags, Arch::X86), "other");
        assert_eq!(reloc_type(flags, Arch::Arm64), "GOT_LOAD_PAGE21");
        let flags = RelocationFlags::MachO {
            r_type: object::macho::X86_64_RELOC_GOT_LOAD,
            r_pcrel: true,
            r_length: 2,
        };
        assert_eq!(reloc_type(flags, Arch::X86), "GOT_LOAD");
        assert_eq!(reloc_type(flags, Arch::Arm64), "other");
    }

    /// A Mach-O object with code `f_a`, `f_b`, `f_c` and one `__DATA,__const`
    /// holding `info_a` (address of `f_a`), then `info_b` (`f_b`) with the
    /// `.alt_entry` `info_b_tail` inside it (`f_c`), as an `ar` archive.
    fn macho_constants(subsections: bool) -> Vec<u8> {
        use object::write::{Object as Writer, Relocation, StandardSection, Symbol, SymbolSection};
        use object::{
            Architecture, BinaryFormat, Endianness, FileFlags, RelocationEncoding, RelocationKind,
            SymbolFlags, SymbolKind, SymbolScope,
        };
        let mut o = Writer::new(
            BinaryFormat::MachO,
            Architecture::Aarch64,
            Endianness::Little,
        );
        if subsections {
            o.flags = FileFlags::MachO {
                flags: object::macho::MH_SUBSECTIONS_VIA_SYMBOLS,
            };
        }
        let text = o.section_id(StandardSection::Text);
        let data = o.section_id(StandardSection::ReadOnlyDataWithRel);
        let ret = [0xc0, 0x03, 0x5f, 0xd6];
        let sym = |o: &mut Writer, name: &str, section, value, kind, flags| {
            o.add_symbol(Symbol {
                name: name.as_bytes().to_vec(),
                value,
                size: 0,
                kind,
                scope: SymbolScope::Linkage,
                weak: false,
                section: SymbolSection::Section(section),
                flags,
            })
        };
        let mut fns = Vec::new();
        for name in ["f_a", "f_b", "f_c"] {
            let at = o.append_section_data(text, &ret, 4);
            fns.push(sym(
                &mut o,
                name,
                text,
                at,
                SymbolKind::Text,
                SymbolFlags::None,
            ));
        }
        o.append_section_data(data, &[0; 24], 8);
        sym(
            &mut o,
            "info_a",
            data,
            0,
            SymbolKind::Data,
            SymbolFlags::None,
        );
        sym(
            &mut o,
            "info_b",
            data,
            8,
            SymbolKind::Data,
            SymbolFlags::None,
        );
        let alt = SymbolFlags::MachO {
            n_type: object::macho::N_SECT | object::macho::N_EXT,
            n_desc: object::macho::N_ALT_ENTRY,
        };
        sym(&mut o, "info_b_tail", data, 16, SymbolKind::Data, alt);
        for (offset, f) in [(0, fns[0]), (8, fns[1]), (16, fns[2])] {
            o.add_relocation(
                data,
                Relocation {
                    offset,
                    symbol: f,
                    addend: 0,
                    flags: object::RelocationFlags::Generic {
                        kind: RelocationKind::Absolute,
                        encoding: RelocationEncoding::Generic,
                        size: 64,
                    },
                },
            )
            .unwrap();
        }
        let obj = o.write().unwrap();
        let mut out = b"!<arch>\n".to_vec();
        out.extend_from_slice(
            format!(
                "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
                "m.o/",
                0,
                0,
                0,
                644,
                obj.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(&obj);
        out
    }

    fn held_fns(subsections: bool) -> HashMap<String, Vec<String>> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("libm.a");
        std::fs::write(&path, macho_constants(subsections)).unwrap();
        let g = build_graph(&[path]).unwrap();
        let mut out: HashMap<String, Vec<String>> = HashMap::new();
        for (symbol, fns) in &g.held_by_symbol {
            let mut names: Vec<String> =
                fns.iter().flat_map(|&i| g.nodes[i].names.clone()).collect();
            names.sort();
            out.insert(symbol.clone(), names);
        }
        out
    }

    /// A Mach-O constant holds the addresses of its own atom, not of the
    /// whole `__DATA,__const` (HELDMAC1: every function-info record of the
    /// macOS runtime held every function any constant names, and 1656 realm
    /// bodies "reached" the held-state dispatch helpers).
    #[test]
    fn macho_data_splits_at_symbols() {
        let held = held_fns(true);
        assert_eq!(held["info_a"], ["f_a"]);
        // `.alt_entry` starts no atom: its relocation is `info_b`'s.
        assert_eq!(held["info_b"], ["f_b", "f_c"]);
        assert_eq!(held["info_b_tail"], ["f_b", "f_c"]);
    }

    /// Without `MH_SUBSECTIONS_VIA_SYMBOLS` the linker keeps the section
    /// whole, and so does the graph.
    #[test]
    fn macho_data_without_subsections_stays_whole() {
        let held = held_fns(false);
        for s in ["info_a", "info_b", "info_b_tail"] {
            assert_eq!(held[s], ["f_a", "f_b", "f_c"], "{s}");
        }
    }

    /// `ltmpN` (section start + addend) and the section's own name reach
    /// every atom; relocations ahead of the first symbol keep the shared names.
    #[test]
    fn macho_temporaries_name_every_atom() {
        let labels: BTreeMap<u64, Vec<String>> = [
            (0x100, vec!["ltmp3".to_owned(), "_a".to_owned()]),
            (0x110, vec!["_b".to_owned()]),
        ]
        .into_iter()
        .collect();
        let targets = vec![
            (0xf8, "head".to_owned()),
            (0x100, "x".to_owned()),
            (0x118, "y".to_owned()),
        ];
        let mut atoms = data_atoms(
            Format::MachO,
            true,
            "__const".to_owned(),
            Some(&labels),
            &HashSet::new(),
            targets,
        );
        atoms.sort();
        assert_eq!(
            atoms,
            [
                (vec!["__const".into(), "ltmp3".into()], vec!["head".into()]),
                (
                    vec!["__const".into(), "ltmp3".into(), "a".into()],
                    vec!["x".into()]
                ),
                (
                    vec!["__const".into(), "ltmp3".into(), "b".into()],
                    vec!["y".into()]
                ),
            ]
        );
    }
}
