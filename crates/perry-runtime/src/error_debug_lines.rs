//! CALLLOC1 — source lines of `Error.stack` frames under `--debug-symbols`,
//! read from the program's own DWARF line table when a stack is rendered.
//!
//! Included from `error_stack_frames.rs` as `mod debug_lines`.
//!
//! # Why
//!
//! #5247 gave a thrown TypeError's `.stack` an `at <file>:<line>` frame by
//! having codegen store the call site in a thread-local before every dynamic
//! dispatch (`js_set_call_location`). That store ran on every such call in a
//! `--debug-symbols` build: 9.4% of a three.js frame, plus most of that
//! frame's `_tlv_get_addr`. V8 records nothing per call; it maps return
//! addresses to positions when a stack is captured.
//!
//! This does the same. Under `--debug-symbols` codegen already emits a DWARF
//! line table (`perry-codegen/src/debug_info.rs`): every instruction carries
//! the line of the most recent `; perrydbg` marker, and where a dispatch used
//! to store its call site, codegen now drops a marker for that call instead,
//! so the dispatch instruction itself carries the call's line. The return
//! address of the innermost JS frame — captured by every `new Error` already
//! (#9486) — minus one is that instruction. Nothing runs per call.
//!
//! # Linking
//!
//! The reader is reachable only through [`js_debug_lines_install`], which
//! codegen calls from each module's string init under `--debug-symbols`. A
//! default build never references it, so none of this is linked there; the
//! render path only loads a null function pointer.
//!
//! # Where the table comes from
//!
//! * ELF: `/proc/self/exe` (the running image even if the path was replaced).
//!   `--debug-symbols` keeps `.debug_line` in the executable (no strip).
//! * Mach-O: Apple's linker leaves DWARF in the objects; Perry runs `dsymutil`
//!   under `--debug-symbols` and writes `<exe>.dSYM`. The dSYM is used only
//!   when its `LC_UUID` equals the running image's, so a dSYM left over from
//!   another build is never read.
//!
//! Built once, on the first rendered stack, from immutable inputs.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

type Resolver = fn(&[usize]) -> Option<String>;

/// The installed resolver, or 0. Written only by [`js_debug_lines_install`].
static RESOLVER: AtomicUsize = AtomicUsize::new(0);

/// Whether a `--debug-symbols` build installed the reader.
pub(crate) fn installed() -> bool {
    RESOLVER.load(Ordering::Relaxed) != 0
}

/// `    at <file>:<line>` of the innermost compiled-JS frame among `pcs`
/// (captured return addresses, innermost first), or `None` when no reader is
/// installed (default build) or that frame's call has no line.
///
/// A frame is compiled JS when its call instruction (return address minus
/// one) lies in a line sequence of a Perry compile unit; runtime frames lie
/// in none and are passed over. The first JS frame decides: its line, or none.
pub(crate) fn innermost_js_line(pcs: &[usize]) -> Option<String> {
    let f = RESOLVER.load(Ordering::Relaxed);
    if f == 0 {
        return None;
    }
    // SAFETY: only `js_debug_lines_install` writes a nonzero value, and it
    // writes a `Resolver`.
    let f: Resolver = unsafe { std::mem::transmute::<usize, Resolver>(f) };
    f(pcs)
}

/// Codegen calls this from every module's string init in a `--debug-symbols`
/// build for a target whose `Error` capture walks native frames.
#[unsafe(no_mangle)]
pub extern "C" fn js_debug_lines_install() {
    RESOLVER.store(resolve as Resolver as usize, Ordering::Relaxed);
}

// Generated-code-only callee: anchor against the auto-optimize LTO dead-strip
// (see project_auto_optimize_keepalive_3320).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_DEBUG_LINES_INSTALL: extern "C" fn() = js_debug_lines_install;

struct LineTable {
    /// Runtime address minus link-time address.
    slide: isize,
    /// `(link-time address, line, file)` of every row of a Perry compile
    /// unit, sorted by address; `file == END` marks the end of a sequence
    /// (not Perry code from there on). Line 0: Perry code with no line.
    rows: Vec<(u64, u32, u32)>,
    files: Vec<String>,
}

const END: u32 = u32::MAX;

fn resolve(pcs: &[usize]) -> Option<String> {
    static TABLE: OnceLock<Option<LineTable>> = OnceLock::new();
    let table = crate::once_init::get_or_init(&TABLE, load).as_ref()?;
    for &pc in pcs {
        let addr = (pc.saturating_sub(1) as isize).wrapping_sub(table.slide) as u64;
        let at = table.rows.partition_point(|row| row.0 <= addr);
        let Some(&(_, line, file)) = at.checked_sub(1).and_then(|i| table.rows.get(i)) else {
            continue;
        };
        if file == END {
            continue;
        }
        if line == 0 {
            return None;
        }
        return Some(format!(
            "    at {}:{}",
            table.files.get(file as usize)?,
            line
        ));
    }
    None
}

/// The debug sections, as owned bytes, and the link-time base of the image.
struct Sections {
    info: Vec<u8>,
    abbrev: Vec<u8>,
    line: Vec<u8>,
    line_str: Vec<u8>,
    str: Vec<u8>,
    /// Link-time address of the image's load base (ELF: the lowest `PT_LOAD`
    /// page; Mach-O: `__TEXT` vmaddr).
    link_base: u64,
}

fn load() -> Option<LineTable> {
    let image_base = super::executable_image_base()?;
    let sections = read_sections(image_base)?;
    let slide = (image_base as isize).wrapping_sub(sections.link_base as isize);
    build_table(&sections, slide)
}

fn build_table(s: &Sections, slide: isize) -> Option<LineTable> {
    use gimli::{AttributeValue, DebugLine, DebugLineStr, DebugStr, EndianSlice};
    let endian = gimli::NativeEndian;
    let debug_line = DebugLine::new(&s.line, endian);
    let debug_line_str = DebugLineStr::new(&s.line_str, endian);
    let debug_str = DebugStr::new(&s.str, endian);
    let mut files: Vec<String> = Vec::new();
    let mut file_ids: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    let mut rows: Vec<(u64, u32, u32)> = Vec::new();
    for (offset, address_size) in perry_line_programs(s) {
        let Ok(program) = debug_line.program(offset, address_size, None, None) else {
            continue;
        };
        let header = program.header();
        let name_of = |value: AttributeValue<EndianSlice<'_, gimli::NativeEndian>, usize>| {
            let bytes = match value {
                AttributeValue::String(r) => Some(r),
                AttributeValue::DebugLineStrRef(o) => debug_line_str.get_str(o).ok(),
                AttributeValue::DebugStrRef(o) => debug_str.get_str(o).ok(),
                _ => None,
            }?;
            Some(String::from_utf8_lossy(bytes.slice()).into_owned())
        };
        // Perry's `DIFile`s name the module label verbatim in the compile
        // unit's directory (`debug_info.rs` `split_path`), which the line
        // table stores as directory index 0: the name alone is the label.
        // Any other directory is joined, as a debugger would.
        let path_of = |entry: &gimli::FileEntry<EndianSlice<'_, gimli::NativeEndian>, usize>| {
            let name = name_of(entry.path_name())?;
            if entry.directory_index() == 0 || name.starts_with('/') {
                return Some(name);
            }
            match entry.directory(header).and_then(name_of) {
                Some(dir) if !dir.is_empty() => Some(format!("{dir}/{name}")),
                _ => Some(name),
            }
        };
        // Program file index -> table file id. DWARF 5 numbers files from 0,
        // DWARF <= 4 from 1 (`LineProgramHeader::file` handles both).
        let version = header.version();
        let first = if version >= 5 { 0u64 } else { 1u64 };
        let count = header.file_names().len() as u64;
        let mut ids: Vec<u32> = Vec::with_capacity(count as usize);
        for index in first..first + count {
            let name = header.file(index).and_then(path_of).unwrap_or_default();
            let next_id = files.len() as u32;
            let id = *file_ids.entry(name.clone()).or_insert_with(|| {
                files.push(name);
                next_id
            });
            ids.push(id);
        }
        let mut program_rows = program.rows();
        while let Ok(Some((_, row))) = program_rows.next_row() {
            if row.end_sequence() {
                rows.push((row.address(), 0, END));
                continue;
            }
            let line = row
                .line()
                .map(|l| l.get().min(u32::MAX as u64 - 1) as u32)
                .unwrap_or(0);
            match row
                .file_index()
                .checked_sub(first)
                .and_then(|i| ids.get(i as usize).copied())
            {
                Some(file) => rows.push((row.address(), line, file)),
                None => rows.push((row.address(), 0, 0)),
            }
        }
    }
    if rows.is_empty() {
        return None;
    }
    // At one address an end of sequence sorts before the start of the next
    // sequence, so a lookup there lands on the start.
    rows.sort_unstable_by_key(|&(addr, _, file)| (addr, file != END));
    Some(LineTable { slide, rows, files })
}

/// `DW_AT_stmt_list` (and address size) of every compile unit whose
/// `DW_AT_producer` is `perry` (`perry-codegen/src/debug_info.rs`). Units of
/// the Rust runtime and of any other linked code are left out: their frames
/// are not JS frames.
fn perry_line_programs(s: &Sections) -> Vec<(gimli::DebugLineOffset<usize>, u8)> {
    use gimli::{AttributeValue, DebugAbbrev, DebugInfo, DebugStr};
    let endian = gimli::NativeEndian;
    let debug_info = DebugInfo::new(&s.info, endian);
    let debug_abbrev = DebugAbbrev::new(&s.abbrev, endian);
    let debug_str = DebugStr::new(&s.str, endian);
    let mut out = Vec::new();
    let mut units = debug_info.units();
    while let Ok(Some(unit)) = units.next() {
        let Ok(abbrevs) = unit.abbreviations(&debug_abbrev) else {
            continue;
        };
        let mut cursor = unit.entries(&abbrevs);
        let Ok(Some(root)) = cursor.next_dfs() else {
            continue;
        };
        let producer = match root.attr_value(gimli::DW_AT_producer) {
            Some(AttributeValue::String(r)) => Some(r),
            Some(AttributeValue::DebugStrRef(o)) => debug_str.get_str(o).ok(),
            _ => None,
        };
        if producer.map(|p| p.slice()) != Some(b"perry".as_slice()) {
            continue;
        }
        if let Some(AttributeValue::DebugLineRef(offset)) = root.attr_value(gimli::DW_AT_stmt_list)
        {
            out.push((offset, unit.encoding().address_size));
        }
    }
    out
}

#[cfg(target_os = "linux")]
fn read_sections(_image_base: usize) -> Option<Sections> {
    use std::os::unix::fs::FileExt;
    let file = std::fs::File::open("/proc/self/exe").ok()?;
    let read = |at: u64, len: usize| -> Option<Vec<u8>> {
        let mut buf = vec![0u8; len];
        file.read_exact_at(&mut buf, at).ok()?;
        Some(buf)
    };
    let ehdr = read(0, 64)?;
    if &ehdr[..4] != b"\x7fELF" || ehdr[4] != 2 {
        return None; // ELF64 only
    }
    let u16_at = |b: &[u8], o: usize| u16::from_ne_bytes([b[o], b[o + 1]]);
    let u32_at = |b: &[u8], o: usize| u32::from_ne_bytes(b[o..o + 4].try_into().unwrap());
    let u64_at = |b: &[u8], o: usize| u64::from_ne_bytes(b[o..o + 8].try_into().unwrap());
    let phoff = u64_at(&ehdr, 32);
    let shoff = u64_at(&ehdr, 40);
    let phentsize = u16_at(&ehdr, 54) as usize;
    let phnum = u16_at(&ehdr, 56) as usize;
    let shentsize = u16_at(&ehdr, 58) as usize;
    let shnum = u16_at(&ehdr, 60) as usize;
    let shstrndx = u16_at(&ehdr, 62) as usize;
    if phentsize < 56 || shentsize < 64 || shstrndx >= shnum {
        return None;
    }
    let phdrs = read(phoff, phentsize * phnum)?;
    let link_base = (0..phnum)
        .map(|i| &phdrs[i * phentsize..])
        .filter(|p| u32_at(p, 0) == 1) // PT_LOAD
        .map(|p| u64_at(p, 16) & !0xfff) // p_vaddr, page aligned
        .min()?;
    let shdrs = read(shoff, shentsize * shnum)?;
    let sh = |i: usize| &shdrs[i * shentsize..(i + 1) * shentsize];
    let strtab = sh(shstrndx);
    let names = read(u64_at(strtab, 24), u64_at(strtab, 32) as usize)?;
    let mut out = Sections {
        info: Vec::new(),
        abbrev: Vec::new(),
        line: Vec::new(),
        line_str: Vec::new(),
        str: Vec::new(),
        link_base,
    };
    for i in 0..shnum {
        let h = sh(i);
        let name_off = u32_at(h, 0) as usize;
        let name = names
            .get(name_off..)
            .and_then(|n| n.split(|&b| b == 0).next())
            .unwrap_or(b"");
        let slot = match name {
            b".debug_info" => &mut out.info,
            b".debug_abbrev" => &mut out.abbrev,
            b".debug_line" => &mut out.line,
            b".debug_line_str" => &mut out.line_str,
            b".debug_str" => &mut out.str,
            _ => continue,
        };
        // SHF_COMPRESSED sections are not read (Perry's link does not compress).
        if u64_at(h, 8) & 0x800 != 0 {
            return None;
        }
        *slot = read(u64_at(h, 24), u64_at(h, 32) as usize)?;
    }
    (!out.line.is_empty()).then_some(out)
}

#[cfg(target_vendor = "apple")]
fn read_sections(image_base: usize) -> Option<Sections> {
    const MH_MAGIC_64: u32 = 0xfeed_facf;
    const LC_SEGMENT_64: u32 = 0x19;
    const LC_UUID: u32 = 0x1b;
    let u32_at = |b: &[u8], o: usize| -> Option<u32> {
        Some(u32::from_ne_bytes(b.get(o..o + 4)?.try_into().ok()?))
    };
    let u64_at = |b: &[u8], o: usize| -> Option<u64> {
        Some(u64::from_ne_bytes(b.get(o..o + 8)?.try_into().ok()?))
    };
    // Load commands of a 64-bit Mach-O image in `b`: (cmd, offset of the command).
    let commands = |b: &[u8]| -> Option<Vec<(u32, usize)>> {
        if u32_at(b, 0)? != MH_MAGIC_64 {
            return None;
        }
        let ncmds = u32_at(b, 16)? as usize;
        let mut at = 32usize;
        let mut out = Vec::with_capacity(ncmds);
        for _ in 0..ncmds {
            let cmd = u32_at(b, at)?;
            let size = u32_at(b, at + 4)? as usize;
            out.push((cmd, at));
            if size == 0 {
                return None;
            }
            at += size;
        }
        Some(out)
    };
    let uuid_of = |b: &[u8], cmds: &[(u32, usize)]| -> Option<[u8; 16]> {
        let &(_, at) = cmds.iter().find(|(cmd, _)| *cmd == LC_UUID)?;
        b.get(at + 8..at + 24)?.try_into().ok()
    };

    // The running image's own header and load commands are mapped readable.
    // SAFETY: `image_base` is this executable's `dli_fbase`, a mapped Mach-O
    // header; `sizeofcmds` bounds the commands that follow it.
    let running = unsafe {
        let header = std::slice::from_raw_parts(image_base as *const u8, 32);
        let sizeofcmds = u32_at(header, 20)? as usize;
        std::slice::from_raw_parts(image_base as *const u8, 32 + sizeofcmds)
    };
    let running_uuid = uuid_of(running, &commands(running)?)?;

    let exe = std::env::current_exe().ok()?;
    let mut dsym = exe.as_os_str().to_owned();
    dsym.push(".dSYM");
    let dwarf = std::path::PathBuf::from(dsym)
        .join("Contents/Resources/DWARF")
        .join(exe.file_name()?);
    let bytes = std::fs::read(dwarf).ok()?;
    let cmds = commands(&bytes)?;
    if uuid_of(&bytes, &cmds)? != running_uuid {
        return None;
    }
    let mut out = Sections {
        info: Vec::new(),
        abbrev: Vec::new(),
        line: Vec::new(),
        line_str: Vec::new(),
        str: Vec::new(),
        link_base: 0,
    };
    for &(cmd, at) in &cmds {
        if cmd != LC_SEGMENT_64 {
            continue;
        }
        let segname = bytes.get(at + 8..at + 24)?;
        let segname = segname.split(|&b| b == 0).next().unwrap_or(b"");
        if segname == b"__TEXT" {
            out.link_base = u64_at(&bytes, at + 24)?;
        }
        if segname != b"__DWARF" {
            continue;
        }
        let nsects = u32_at(&bytes, at + 64)? as usize;
        for i in 0..nsects {
            let s = at + 72 + i * 80;
            let sectname = bytes.get(s..s + 16)?;
            let sectname = sectname.split(|&b| b == 0).next().unwrap_or(b"");
            let slot = match sectname {
                b"__debug_info" => &mut out.info,
                b"__debug_abbrev" => &mut out.abbrev,
                b"__debug_line" => &mut out.line,
                b"__debug_line_str" => &mut out.line_str,
                b"__debug_str" => &mut out.str,
                _ => continue,
            };
            let size = u64_at(&bytes, s + 40)? as usize;
            let offset = u32_at(&bytes, s + 48)? as usize;
            *slot = bytes.get(offset..offset + size)?.to_vec();
        }
    }
    (!out.line.is_empty() && out.link_base != 0).then_some(out)
}
