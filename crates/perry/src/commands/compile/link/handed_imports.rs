//! A native library's `programAccess: "handed"` declaration, verified
//! against its archive.
//!
//! The declaration is the premise of the native-born result rule: the
//! library's code reaches program values only through what its calls are
//! handed. What the library's code can do to the program is bounded by the
//! runtime entries it imports, so the check is on those: every runtime entry
//! that code or data reachable from the archive's entry points refers to
//! must be one that works on its operands only
//! (`perry_api_manifest::RuntimeReach::Handed`).
//!
//! Reachability is the linker's: an archive holds a whole `perry-ffi` and a
//! whole standard library, of which a link keeps what the entry points
//! refer to. The unit is the section (ELF, COFF) or the symbol's extent
//! (Mach-O objects that mark `MH_SUBSECTIONS_VIA_SYMBOLS`). The entry
//! points are every global definition that the rest of the link can name
//! (one that is not a Rust-mangled name: such a name carries a crate hash)
//! and the initializer and finalizer sections.
use object::read::archive::ArchiveFile;
use object::{Object, ObjectSection, ObjectSymbol, RelocationTarget, SectionIndex, SymbolKind};
use std::collections::{BTreeMap, HashMap, HashSet};

const MH_SUBSECTIONS_VIA_SYMBOLS: u32 = 0x2000;

struct Member<'a> {
    file: object::File<'a>,
    /// Per section, the sorted section offsets where a symbol's extent
    /// starts; without an entry the section is one unit.
    starts: HashMap<SectionIndex, Vec<u64>>,
    /// Per section, its relocations by offset, read when first reached.
    relocations: HashMap<SectionIndex, Vec<(u64, RelocationTarget)>>,
}

/// (member, section, unit of the section).
type Unit = (usize, SectionIndex, usize);

impl Member<'_> {
    fn unit(&self, section: SectionIndex, offset: u64) -> usize {
        match self.starts.get(&section) {
            Some(starts) => starts.partition_point(|&s| s <= offset).saturating_sub(1),
            None => 0,
        }
    }
    fn units(&self, section: SectionIndex) -> usize {
        self.starts.get(&section).map_or(1, |s| s.len().max(1))
    }
    fn extent(&self, section: SectionIndex, unit: usize) -> (u64, u64) {
        match self.starts.get(&section) {
            Some(starts) if !starts.is_empty() => (
                if unit == 0 { 0 } else { starts[unit] },
                starts.get(unit + 1).copied().unwrap_or(u64::MAX),
            ),
            _ => (0, u64::MAX),
        }
    }
}

fn runs_unasked(section: &str) -> bool {
    [".init_array", ".preinit_array", ".fini_array", ".ctors", ".dtors", ".CRT$X"]
        .iter()
        .any(|p| section.starts_with(p))
        || section == "__mod_init_func"
        || section == "__mod_term_func"
}

/// The symbols the archive (or object) `data` leaves undefined that its
/// reachable code and data refer to, each with the entry point it was first
/// reached from. Names are as in C (no Mach-O underscore).
pub(crate) fn reached_imports(data: &[u8]) -> Result<BTreeMap<String, String>, String> {
    let mut members = Vec::new();
    let mut parse = |name: &str, bytes| -> Result<(), String> {
        let file = object::File::parse(bytes)
            .map_err(|e| format!("member `{name}` is not an object file ({e})"))?;
        members.push(Member {
            file,
            starts: HashMap::new(),
            relocations: HashMap::new(),
        });
        Ok(())
    };
    match ArchiveFile::parse(data) {
        Ok(archive) => {
            for member in archive.members() {
                let member = member.map_err(|e| e.to_string())?;
                let name = String::from_utf8_lossy(member.name()).into_owned();
                parse(&name, member.data(data).map_err(|e| e.to_string())?)?;
            }
        }
        Err(_) => parse("", data)?,
    }
    let c_name = |file: &object::File<'_>, name: &str| -> String {
        match file.format() {
            object::BinaryFormat::MachO => name.strip_prefix('_').unwrap_or(name).to_owned(),
            _ => name.to_owned(),
        }
    };
    // The archive's global definitions, the first of a name as the linker
    // takes it, and the entry points.
    let mut defined: HashMap<String, Unit> = HashMap::new();
    let mut work: Vec<(Unit, String)> = Vec::new();
    for (mi, m) in members.iter_mut().enumerate() {
        let split = matches!(
            m.file.flags(),
            object::FileFlags::MachO { flags } if flags.0 & MH_SUBSECTIONS_VIA_SYMBOLS != 0
        );
        let mut globals = Vec::new();
        for symbol in m.file.symbols() {
            let Some(si) = symbol.section_index() else { continue };
            if symbol.is_undefined() {
                continue;
            }
            let Ok(section) = m.file.section_by_index(si) else { continue };
            let offset = symbol.address().wrapping_sub(section.address());
            if split && symbol.kind() != SymbolKind::Section {
                m.starts.entry(si).or_default().push(offset);
            }
            if symbol.is_global() {
                if let Ok(name) = symbol.name() {
                    globals.push((name.to_owned(), si, offset));
                }
            }
        }
        for starts in m.starts.values_mut() {
            starts.sort_unstable();
            starts.dedup();
        }
        for (name, si, offset) in globals {
            let unit = (mi, si, m.unit(si, offset));
            if rustc_demangle::try_demangle(&name).is_err() {
                work.push((unit, c_name(&m.file, &name)));
            }
            defined.entry(name).or_insert(unit);
        }
        for section in m.file.sections() {
            if section.name().is_ok_and(runs_unasked) {
                for unit in 0..m.units(section.index()) {
                    work.push(((mi, section.index(), unit), "an initializer".to_owned()));
                }
            }
        }
    }
    let mut seen: HashSet<Unit> = HashSet::new();
    let mut imports = BTreeMap::new();
    while let Some(((mi, si, unit), root)) = work.pop() {
        if !seen.insert((mi, si, unit)) {
            continue;
        }
        let m = &mut members[mi];
        if !m.relocations.contains_key(&si) {
            let mut list: Vec<(u64, RelocationTarget)> = match m.file.section_by_index(si) {
                Ok(section) => section.relocations().map(|(o, r)| (o, r.target())).collect(),
                Err(_) => Vec::new(),
            };
            list.sort_by_key(|r| r.0);
            m.relocations.insert(si, list);
        }
        let m = &members[mi];
        let (from, to) = m.extent(si, unit);
        let list = &m.relocations[&si];
        let first = list.partition_point(|r| r.0 < from);
        for &(offset, target) in &list[first..] {
            if offset >= to {
                break;
            }
            let whole = |section: SectionIndex, work: &mut Vec<(Unit, String)>| {
                for unit in 0..m.units(section) {
                    work.push(((mi, section, unit), root.clone()));
                }
            };
            match target {
                RelocationTarget::Symbol(index) => {
                    let Ok(symbol) = m.file.symbol_by_index(index) else { continue };
                    if symbol.is_undefined() {
                        let Ok(name) = symbol.name() else { continue };
                        match defined.get(name) {
                            Some(&unit) => work.push((unit, root.clone())),
                            None => {
                                imports
                                    .entry(c_name(&m.file, name))
                                    .or_insert_with(|| root.clone());
                            }
                        }
                    } else if let Some(section) = symbol.section_index() {
                        if symbol.kind() == SymbolKind::Section {
                            whole(section, &mut work);
                        } else if let Ok(s) = m.file.section_by_index(section) {
                            let offset = symbol.address().wrapping_sub(s.address());
                            work.push(((mi, section, m.unit(section, offset)), root.clone()));
                        }
                    }
                }
                // A reference by section and addend: the whole section.
                RelocationTarget::Section(section) => whole(section, &mut work),
                _ => {}
            }
        }
    }
    Ok(imports)
}

/// The global symbols the archive at `path` defines, by its symbol index,
/// as in C.
fn defines(path: &std::path::Path, out: &mut HashSet<String>) -> Result<(), String> {
    let at = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let data = std::fs::read(path).map_err(|e| at(&e))?;
    let archive = ArchiveFile::parse(&*data).map_err(|e| at(&e))?;
    let macho = archive.members().flatten().next().is_some_and(|m| {
        m.data(&*data)
            .ok()
            .and_then(|d| object::File::parse(d).ok())
            .is_some_and(|f| f.format() == object::BinaryFormat::MachO)
    });
    let index = archive
        .symbols()
        .map_err(|e| at(&e))?
        .ok_or_else(|| at(&"the archive has no symbol index"))?;
    for symbol in index {
        let name = String::from_utf8_lossy(symbol.map_err(|e| at(&e))?.name()).into_owned();
        out.insert(match name.strip_prefix('_') {
            Some(c) if macho => c.to_owned(),
            _ => name,
        });
    }
    Ok(())
}

/// `Err` names the first runtime entry the archive of a library that
/// declares `programAccess: "handed"` reaches and may not. A runtime entry
/// is an import that one of `runtime_archives` (the runtime archives of
/// this link) defines, or one in the runtime's export namespace
/// (`perry_api_manifest::is_runtime_entry`: the other archives the
/// compiler adds to a link export there).
pub(crate) fn verify(
    module: &str,
    archive: &std::path::Path,
    runtime_archives: &[&std::path::Path],
) -> Result<(), String> {
    let unverified = |why: String| {
        format!(
            "native library `{module}` declares programAccess \"handed\", which cannot be \
             verified on {}: {why}",
            archive.display()
        )
    };
    let mut runtime = HashSet::new();
    for path in runtime_archives {
        defines(path, &mut runtime).map_err(unverified)?;
    }
    let data = std::fs::read(archive).map_err(|e| unverified(e.to_string()))?;
    if object::File::parse(&*data).is_ok_and(|f| f.kind() != object::ObjectKind::Relocatable) {
        return Err(unverified("it is a linked image, not an archive".to_owned()));
    }
    let imports = reached_imports(&data).map_err(unverified)?;
    for (symbol, root) in &imports {
        if !runtime.contains(symbol) && !perry_api_manifest::is_runtime_entry(symbol) {
            continue;
        }
        let why = match perry_api_manifest::runtime_reach(symbol) {
            Some(perry_api_manifest::RuntimeReach::Handed(_)) => continue,
            Some(perry_api_manifest::RuntimeReach::Program) => "reaches program state",
            None => "is no entry of the native-library ABI",
        };
        return Err(format!(
            "native library `{module}` declares programAccess \"handed\", but its archive \
             imports the runtime entry `{symbol}` (reached from `{root}`), which {why}. \
             Remove the declaration or the use."
        ));
    }
    Ok(())
}
