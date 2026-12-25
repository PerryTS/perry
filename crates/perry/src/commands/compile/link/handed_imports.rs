//! A native library's `programAccess: "handed"` declaration, verified
//! against its archive.
//!
//! The declaration is the premise of the native-born result rule: the
//! library's code reaches program values only through what its calls are
//! handed. What the library's code can do to the program is bounded by the
//! runtime entries it imports, so the check is on those: every runtime entry
//! that code or data reachable from the archive's entry points refers to
//! must be one that works on its operands only.
//!
//! In the runtime's export namespace (`perry_api_manifest::is_runtime_entry`)
//! that is the classification's word (`RuntimeReach::Handed`). The runtime
//! archives also define symbols outside it: they hold the C math names, the
//! compiler's arithmetic helpers and whole C libraries. Such an import is
//! decided by the code it resolves to, with the same reachability, now over
//! the runtime archives: it works on its operands only when what its
//! definition reaches holds no storage (no writable or thread-local section,
//! no common symbol) and names no entry of the namespace but a `Handed` one.
//! The walk ends at the panic handler: the runtime archives are built with
//! `panic = "abort"`, so a panic ends the process (a bounds check in a math
//! kernel reaches it).
//! Code that refers to no storage of the link computes from its operands and
//! from the memory they address, which the library's own code can do too.
//!
//! Reachability is the linker's: an archive holds a whole `perry-ffi` and a
//! whole standard library, of which a link keeps what the entry points
//! refer to. The unit is the section (ELF, COFF) or the symbol's extent
//! (Mach-O objects that mark `MH_SUBSECTIONS_VIA_SYMBOLS`). The entry
//! points are every global definition that the rest of the link can name
//! (one that is not a Rust-mangled name: such a name carries a crate hash)
//! and the initializer and finalizer sections.
use object::read::archive::ArchiveFile;
use object::{
    Object, ObjectSection, ObjectSymbol, RelocationTarget, SectionIndex, SectionKind, SymbolKind,
};
use perry_api_manifest::RuntimeReach;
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

/// What a relocation of a unit refers to.
enum Ref<'a> {
    /// A unit of the same member.
    Unit(SectionIndex, usize),
    /// A section of the same member, by section and addend: all of it.
    Section(SectionIndex),
    /// A symbol the member leaves undefined.
    Undefined(&'a str),
    /// A common symbol: storage the linker allocates.
    Common(&'a str),
}

impl<'a> Member<'a> {
    /// The member with its units, and its global definitions (name, section,
    /// section offset).
    fn load(file: object::File<'a>) -> (Self, Vec<(&'a str, SectionIndex, u64)>) {
        let split = matches!(
            file.flags(),
            object::FileFlags::MachO { flags } if flags.0 & MH_SUBSECTIONS_VIA_SYMBOLS != 0
        );
        let mut starts: HashMap<SectionIndex, Vec<u64>> = HashMap::new();
        let mut globals = Vec::new();
        for symbol in file.symbols() {
            let Some(si) = symbol.section_index() else {
                // A COFF weak external is defined by its default symbol.
                if let (Some((si, offset)), Ok(name)) =
                    (coff_weak_default(&file, symbol.index()), symbol.name())
                {
                    globals.push((name, si, offset));
                }
                continue;
            };
            if symbol.is_undefined() {
                continue;
            }
            let Ok(section) = file.section_by_index(si) else {
                continue;
            };
            let offset = symbol.address().wrapping_sub(section.address());
            if split && symbol.kind() != SymbolKind::Section {
                starts.entry(si).or_default().push(offset);
            }
            if symbol.is_global() {
                if let Ok(name) = symbol.name() {
                    globals.push((name, si, offset));
                }
            }
        }
        for starts in starts.values_mut() {
            starts.sort_unstable();
            starts.dedup();
        }
        let member = Member {
            file,
            starts,
            relocations: HashMap::new(),
        };
        (member, globals)
    }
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
    /// What the relocations of `unit` of `section` refer to.
    fn refs(&mut self, si: SectionIndex, unit: usize) -> Vec<Ref<'a>> {
        if !self.relocations.contains_key(&si) {
            let mut list: Vec<(u64, RelocationTarget)> = match self.file.section_by_index(si) {
                Ok(section) => section
                    .relocations()
                    .map(|(o, r)| (o, r.target()))
                    .collect(),
                Err(_) => Vec::new(),
            };
            list.sort_by_key(|r| r.0);
            self.relocations.insert(si, list);
        }
        let (from, to) = self.extent(si, unit);
        let list = &self.relocations[&si];
        let first = list.partition_point(|r| r.0 < from);
        let mut refs = Vec::new();
        for &(offset, target) in &list[first..] {
            if offset >= to {
                break;
            }
            match target {
                RelocationTarget::Symbol(index) => {
                    let Ok(symbol) = self.file.symbol_by_index(index) else {
                        continue;
                    };
                    // A COFF weak external has no section: its name decides.
                    if symbol.is_undefined()
                        || (symbol.is_weak() && symbol.section_index().is_none())
                    {
                        if let Ok(name) = symbol.name() {
                            refs.push(Ref::Undefined(name));
                        }
                    } else if symbol.is_common() {
                        refs.push(Ref::Common(symbol.name().unwrap_or("")));
                    } else if let Some(section) = symbol.section_index() {
                        if symbol.kind() == SymbolKind::Section {
                            refs.push(Ref::Section(section));
                        } else if let Ok(s) = self.file.section_by_index(section) {
                            let offset = symbol.address().wrapping_sub(s.address());
                            refs.push(Ref::Unit(section, self.unit(section, offset)));
                        }
                    }
                }
                RelocationTarget::Section(section) => refs.push(Ref::Section(section)),
                _ => {}
            }
        }
        refs
    }
}

/// Where the default definition of the COFF weak external `index` is (section
/// and section offset); `None` for any other symbol, and for a default that
/// has no section of this object.
fn coff_weak_default(
    file: &object::File<'_>,
    index: object::SymbolIndex,
) -> Option<(SectionIndex, u64)> {
    let symbol = file.symbol_by_index(index).ok()?;
    if !symbol.is_weak() {
        return None;
    }
    let default = match file {
        object::File::Coff(f) => f.coff_symbol_table().aux_weak_external(index),
        object::File::CoffBig(f) => f.coff_symbol_table().aux_weak_external(index),
        _ => return None,
    }
    .ok()?
    .default_symbol();
    let default = file.symbol_by_index(default).ok()?;
    let si = default.section_index()?;
    let section = file.section_by_index(si).ok()?;
    Some((si, default.address().wrapping_sub(section.address())))
}

fn is_macho(file: &object::File<'_>) -> bool {
    file.format() == object::BinaryFormat::MachO
}

/// A symbol's name as in C (no Mach-O underscore).
fn c_name(macho: bool, name: &str) -> &str {
    match name.strip_prefix('_') {
        Some(c) if macho => c,
        _ => name,
    }
}

fn runs_unasked(section: &str) -> bool {
    [
        ".init_array",
        ".preinit_array",
        ".fini_array",
        ".ctors",
        ".dtors",
        ".CRT$X",
    ]
    .iter()
    .any(|p| section.starts_with(p))
        || section == "__mod_init_func"
        || section == "__mod_term_func"
}

/// Whether a section is storage: memory the running program can write, or
/// has one copy of per thread. Constant data that the loader relocates and
/// then maps read-only is none.
fn is_storage(section: &object::Section<'_, '_>) -> bool {
    match section.kind() {
        SectionKind::Text
        | SectionKind::ReadOnlyData
        | SectionKind::ReadOnlyDataWithRel
        | SectionKind::ReadOnlyString => false,
        // Not loaded.
        SectionKind::Debug
        | SectionKind::DebugString
        | SectionKind::Note
        | SectionKind::Metadata
        | SectionKind::Linker
        | SectionKind::Other
        | SectionKind::OtherString => false,
        SectionKind::Data => {
            let name = section.name().unwrap_or("");
            let relocated_constants = name.starts_with(".data.rel.ro")
                || (name == "__const" && matches!(section.segment_name(), Ok(Some("__DATA"))));
            !relocated_constants
        }
        _ => true,
    }
}

/// Whether an archive member is a COFF short import: it holds no code or data,
/// only the name of a DLL's function. What refers to that function names it
/// as an import, which is judged like any other.
fn is_dll_import(member: &[u8]) -> bool {
    object::read::coff::ImportFile::parse(member).is_ok()
}

/// The symbols the archive (or object) `data` leaves undefined that its
/// reachable code and data refer to, each with the entry point it was first
/// reached from. Names are as in C (no Mach-O underscore).
pub(crate) fn reached_imports(data: &[u8]) -> Result<BTreeMap<String, String>, String> {
    let mut files = Vec::new();
    let mut parse = |name: &str, bytes| -> Result<(), String> {
        if is_dll_import(bytes) {
            return Ok(());
        }
        files.push(
            object::File::parse(bytes)
                .map_err(|e| format!("member `{name}` is not an object file ({e})"))?,
        );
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
    // The archive's global definitions, the first of a name as the linker
    // takes it, and the entry points.
    let mut members = Vec::new();
    let mut defined: HashMap<&str, Unit> = HashMap::new();
    let mut work: Vec<(Unit, String)> = Vec::new();
    for (mi, file) in files.into_iter().enumerate() {
        let macho = is_macho(&file);
        let (m, globals) = Member::load(file);
        for (name, si, offset) in globals {
            let unit = (mi, si, m.unit(si, offset));
            if rustc_demangle::try_demangle(name).is_err() {
                work.push((unit, c_name(macho, name).to_owned()));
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
        members.push(m);
    }
    let mut seen: HashSet<Unit> = HashSet::new();
    let mut imports = BTreeMap::new();
    while let Some(((mi, si, unit), root)) = work.pop() {
        if !seen.insert((mi, si, unit)) {
            continue;
        }
        let m = &mut members[mi];
        for r in m.refs(si, unit) {
            match r {
                Ref::Unit(section, unit) => work.push(((mi, section, unit), root.clone())),
                Ref::Section(section) => {
                    for unit in 0..m.units(section) {
                        work.push(((mi, section, unit), root.clone()));
                    }
                }
                Ref::Undefined(name) => match defined.get(name) {
                    Some(&unit) => work.push((unit, root.clone())),
                    None => {
                        imports
                            .entry(c_name(is_macho(&m.file), name).to_owned())
                            .or_insert_with(|| root.clone());
                    }
                },
                // The library's own storage.
                Ref::Common(_) => {}
            }
        }
    }
    Ok(imports)
}

struct RuntimeArchive<'a> {
    path: &'a std::path::Path,
    data: &'a [u8],
    archive: ArchiveFile<'a>,
    macho: bool,
    /// The archive's symbol index: per global name (as in the objects), the
    /// offset of the first member that defines it, as the linker takes it.
    index: HashMap<&'a [u8], u64>,
}

struct RuntimeMember<'a> {
    member: Member<'a>,
    globals: HashMap<&'a str, (SectionIndex, u64)>,
    /// The units where the walk stops: the definitions of the runtime's
    /// export namespace (as in C), which the classification decides, also
    /// when a definition of the same member reaches them without naming them
    /// as an import, and the panic handler.
    stops: HashMap<(SectionIndex, usize), Stop<'a>>,
    /// A global name of a unit, for the path in a refusal.
    names: HashMap<(SectionIndex, usize), &'a str>,
}

#[derive(Clone, Copy)]
enum Stop<'a> {
    /// A definition in the runtime's export namespace.
    Entry(&'a str),
    /// The panic handler: the definition rustc gives `#[panic_handler]`
    /// (`__rustc::rust_begin_unwind`), which every panic of core and of
    /// `std::panic!` with a format reaches. The runtime archives are built
    /// with `panic = "abort"`, so it ends the process: no program code runs
    /// after it, and whatever it touches the program never observes.
    PanicHandler,
}

/// Whether `name` (as in the object) is rustc's symbol for the panic handler.
fn is_panic_handler(name: &str) -> bool {
    let raw = name
        .strip_prefix('_')
        .filter(|r| r.starts_with("_R"))
        .unwrap_or(name);
    rustc_demangle::try_demangle(raw)
        .is_ok_and(|d| format!("{d:#}") == "__rustc::rust_begin_unwind")
}

/// The runtime archives of a link, their members read when first reached.
pub(crate) struct Runtime<'a> {
    archives: Vec<RuntimeArchive<'a>>,
    members: Vec<RuntimeMember<'a>>,
    /// (archive, member offset) to its place in `members`.
    loaded: HashMap<(usize, u64), usize>,
    /// The units of finished walks: they hold no storage and reach no
    /// refused entry.
    clear: HashSet<Unit>,
}

impl<'a> Runtime<'a> {
    pub(crate) fn new(archives: &[(&'a std::path::Path, &'a [u8])]) -> Result<Self, String> {
        let mut list = Vec::new();
        for &(path, data) in archives {
            let at = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
            let archive = ArchiveFile::parse(data).map_err(|e| at(&e))?;
            let macho = archive.members().flatten().next().is_some_and(|m| {
                m.data(data)
                    .ok()
                    .and_then(|d| object::File::parse(d).ok())
                    .is_some_and(|f| is_macho(&f))
            });
            let symbols = archive
                .symbols()
                .map_err(|e| at(&e))?
                .ok_or_else(|| at(&"the archive has no symbol index"))?;
            let mut index = HashMap::new();
            for symbol in symbols {
                let symbol = symbol.map_err(|e| at(&e))?;
                index.entry(symbol.name()).or_insert(symbol.offset().0);
            }
            list.push(RuntimeArchive {
                path,
                data,
                archive,
                macho,
                index,
            });
        }
        Ok(Runtime {
            archives: list,
            members: Vec::new(),
            loaded: HashMap::new(),
            clear: HashSet::new(),
        })
    }

    /// The units that define the symbol `name` (as in C), one per archive
    /// that has it.
    fn definitions(&mut self, name: &str) -> Result<Vec<Unit>, String> {
        let mut units = Vec::new();
        for ai in 0..self.archives.len() {
            let a = &self.archives[ai];
            let raw = if a.macho {
                format!("_{name}")
            } else {
                name.to_owned()
            };
            let Some(&offset) = a.index.get(raw.as_bytes()) else {
                continue;
            };
            let mi = match self.loaded.get(&(ai, offset)) {
                Some(&mi) => mi,
                None => {
                    let at = |e: &dyn std::fmt::Display| {
                        format!(
                            "{}: the member that defines `{name}`: {e}",
                            a.path.display()
                        )
                    };
                    let member = a
                        .archive
                        .member(object::read::archive::ArchiveOffset(offset))
                        .map_err(|e| at(&e))?;
                    let data = member.data(a.data).map_err(|e| at(&e))?;
                    // A DLL's function is the system's.
                    if is_dll_import(data) {
                        continue;
                    }
                    let file = object::File::parse(data).map_err(|e| at(&e))?;
                    let (member, globals) = Member::load(file);
                    let mut by_name = HashMap::new();
                    let mut stops = HashMap::new();
                    let mut names = HashMap::new();
                    for (name, si, offset) in globals {
                        by_name.entry(name).or_insert((si, offset));
                        let unit = (si, member.unit(si, offset));
                        names.entry(unit).or_insert(name);
                        let c = c_name(a.macho, name);
                        if perry_api_manifest::is_runtime_entry(c) {
                            stops.insert(unit, Stop::Entry(c));
                        } else if is_panic_handler(name) {
                            stops.insert(unit, Stop::PanicHandler);
                        }
                    }
                    self.members.push(RuntimeMember {
                        member,
                        globals: by_name,
                        stops,
                        names,
                    });
                    self.loaded.insert((ai, offset), self.members.len() - 1);
                    self.members.len() - 1
                }
            };
            let m = &self.members[mi];
            match m.globals.get(raw.as_str()) {
                Some(&(si, offset)) => units.push((mi, si, m.member.unit(si, offset))),
                // A common symbol, or an index that names what the member
                // does not define in a section.
                None => {
                    return Err(format!(
                        "is storage the runtime allocates (`{name}` has no section in {})",
                        self.archives[ai].path.display()
                    ))
                }
            }
        }
        Ok(units)
    }

    /// Whether the import `symbol` (as in C) of a library, outside the
    /// runtime's export namespace, works on its operands only: `Err` says
    /// what its definition in the runtime archives reaches. A symbol no
    /// runtime archive defines is the system's.
    pub(crate) fn operands_only(&mut self, symbol: &str) -> Result<(), String> {
        let mut work: Vec<(Unit, Option<Unit>)> = self
            .definitions(symbol)?
            .into_iter()
            .map(|u| (u, None))
            .collect();
        // This walk's units, each with the unit it was first reached from:
        // clear once all of it is.
        let mut seen: HashMap<Unit, Option<Unit>> = HashMap::new();
        while let Some((at, from)) = work.pop() {
            if self.clear.contains(&at) || seen.contains_key(&at) {
                continue;
            }
            seen.insert(at, from);
            if let Err(why) = self.unit_refs(at, &mut work) {
                return Err(format!("{why}{}", self.path(&seen, at)));
            }
        }
        self.clear.extend(seen.into_keys());
        Ok(())
    }

    /// Checks the unit `at` and queues what it refers to.
    fn unit_refs(&mut self, at: Unit, work: &mut Vec<(Unit, Option<Unit>)>) -> Result<(), String> {
        let (mi, si, unit) = at;
        let m = &mut self.members[mi];
        match m.stops.get(&(si, unit)) {
            Some(&Stop::Entry(name)) => return entry_reach(name),
            Some(Stop::PanicHandler) => return Ok(()),
            None => {}
        }
        let macho = is_macho(&m.member.file);
        if let Ok(section) = m.member.file.section_by_index(si) {
            if is_storage(&section) {
                return Err(format!(
                    "refers to storage of the runtime (section `{}`)",
                    section.name().unwrap_or("?")
                ));
            }
        }
        for r in m.member.refs(si, unit) {
            match r {
                Ref::Unit(section, unit) => work.push(((mi, section, unit), Some(at))),
                Ref::Section(section) => {
                    let units = self.members[mi].member.units(section);
                    work.extend((0..units).map(|unit| ((mi, section, unit), Some(at))));
                }
                Ref::Common(name) => {
                    return Err(format!(
                        "refers to storage of the runtime (`{}`)",
                        c_name(macho, name)
                    ))
                }
                Ref::Undefined(name) => {
                    let name = c_name(macho, name);
                    if perry_api_manifest::is_runtime_entry(name) {
                        entry_reach(name)?;
                    } else {
                        let units = self.definitions(name)?;
                        work.extend(units.into_iter().map(|u| (u, Some(at))));
                    }
                }
            }
        }
        Ok(())
    }

    /// ` (through a, b, ...)`: the named units from the definition to `at`.
    fn path(&self, seen: &HashMap<Unit, Option<Unit>>, at: Unit) -> String {
        let mut names = Vec::new();
        let mut cur = Some(at);
        while let Some(u) = cur {
            let m = &self.members[u.0];
            if let Some(name) = m.names.get(&(u.1, u.2)) {
                let macho = is_macho(&m.member.file);
                let raw = c_name(macho, name);
                names.push(match rustc_demangle::try_demangle(raw) {
                    Ok(d) => format!("{d:#}"),
                    Err(_) => raw.to_owned(),
                });
            }
            cur = seen.get(&u).copied().flatten();
        }
        if names.len() <= 1 {
            return String::new();
        }
        names.reverse();
        format!(" (through {})", names.join(" -> "))
    }
}

/// `Err` says why the runtime entry `name` (in the export namespace) that a
/// runtime definition reaches can touch program values.
fn entry_reach(name: &str) -> Result<(), String> {
    match perry_api_manifest::runtime_reach(name) {
        Some(RuntimeReach::Handed(_)) => Ok(()),
        Some(RuntimeReach::Program) => Err(format!(
            "reaches the runtime entry `{name}`, which reaches program state"
        )),
        None => Err(format!(
            "reaches the runtime entry `{name}`, which is no entry of the native-library ABI"
        )),
    }
}

/// `Err` names the first runtime entry the archive of a library that
/// declares `programAccess: "handed"` reaches and may not. A runtime entry
/// is an import in the runtime's export namespace
/// (`perry_api_manifest::is_runtime_entry`: the other archives the compiler
/// adds to a link export there too), which the classification decides, or
/// one that a runtime archive of this link (`runtime_archives`) defines,
/// which its definition decides (`Runtime::operands_only`).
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
    let mut runtime_data = Vec::new();
    for path in runtime_archives {
        runtime_data
            .push(std::fs::read(path).map_err(|e| unverified(format!("{}: {e}", path.display())))?);
    }
    let runtime_archives: Vec<(&std::path::Path, &[u8])> = runtime_archives
        .iter()
        .copied()
        .zip(runtime_data.iter().map(|d| &d[..]))
        .collect();
    let mut runtime = Runtime::new(&runtime_archives).map_err(unverified)?;
    let data = std::fs::read(archive).map_err(|e| unverified(e.to_string()))?;
    if object::File::parse(&*data).is_ok_and(|f| f.kind() != object::ObjectKind::Relocatable) {
        return Err(unverified(
            "it is a linked image, not an archive".to_owned(),
        ));
    }
    let imports = reached_imports(&data).map_err(unverified)?;
    for (symbol, root) in &imports {
        let why = match perry_api_manifest::runtime_reach(symbol) {
            Some(RuntimeReach::Handed(_)) => continue,
            Some(RuntimeReach::Program) => "reaches program state".to_owned(),
            None if perry_api_manifest::is_runtime_entry(symbol) => {
                "is no entry of the native-library ABI".to_owned()
            }
            None => match runtime.operands_only(symbol) {
                Ok(()) => continue,
                Err(why) => why,
            },
        };
        return Err(format!(
            "native library `{module}` declares programAccess \"handed\", but its archive \
             imports the runtime entry `{symbol}` (reached from `{root}`), which {why}. \
             Remove the declaration or the use."
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{is_dll_import, reached_imports, verify};
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// `lib<name>.a` in `dir` from C sources, each function and object in
    /// its own section; `None` without a C compiler.
    fn archive(dir: &Path, name: &str, sources: &[&str]) -> Option<PathBuf> {
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
        Command::new(&cc).arg("--version").output().ok()?;
        let path = dir.join(format!("lib{name}.a"));
        let mut ar = Command::new("ar");
        ar.current_dir(dir).arg("rcs").arg(&path);
        for (i, text) in sources.iter().enumerate() {
            let file = format!("{name}{i}.c");
            std::fs::write(dir.join(&file), text).unwrap();
            let object = format!("{name}{i}.o");
            let done = Command::new(&cc)
                .current_dir(dir)
                .args([
                    "-c",
                    "-fPIC",
                    "-ffunction-sections",
                    "-fdata-sections",
                    "-w",
                ])
                .args([&file, "-o", &object])
                .status()
                .ok()?;
            assert!(done.success(), "compile {file}");
            ar.arg(object);
        }
        assert!(ar.status().ok()?.success(), "archive {name}");
        Some(path)
    }

    /// A stand-in for the runtime archives. Outside the export namespace it
    /// defines a math name over constants and a second object, and names
    /// that keep a counter, a thread-local, call a lookup entry (directly,
    /// through another function, through a table of constants) and call an
    /// allowed entry.
    const RUNTIME: &[&str] = &[
        "static const double scale[2] = {0.5, 2.0};
         double x8_kernel(double x);
         double acos(double x) { return x8_kernel(x) * scale[1]; }",
        "double x8_kernel(double x) { return x + 1.0; }
         int x8_count(void) { static int n; return ++n; }
         int x8_tls(void) { static _Thread_local int t; return ++t; }",
        "double js_object_get_field_by_name(double, double);
         void js_object_set_field(void *, unsigned, double);
         double x8_lookup(double o) { return js_object_get_field_by_name(o, 0); }
         double x8_through(double o) { return x8_lookup(o); }
         static double (*const table[1])(double) = {x8_lookup};
         double x8_dispatch(double o) { return table[0](o); }
         void x8_set(void *o, double v) { js_object_set_field(o, 0, v); }",
    ];

    /// The verdict on a library whose one function calls `callee`.
    fn calls(callee: &str, runtime: &[&str]) -> Option<Result<(), String>> {
        let dir = tempfile::tempdir().expect("tempdir");
        let runtime = archive(dir.path(), "rt", runtime)?;
        let library = format!(
            "double {callee}(double);
             double js_x8_entry(double x) {{ return {callee}(x); }}"
        );
        let library = archive(dir.path(), "x8", &[&library])?;
        Some(verify("x8", &library, &[&runtime]))
    }

    #[test]
    fn a_math_name_the_runtime_defines_is_allowed() {
        let Some(verdict) = calls("acos", RUNTIME) else {
            return;
        };
        assert_eq!(verdict, Ok(()));
    }

    #[test]
    fn a_name_no_runtime_archive_defines_is_the_systems() {
        let Some(verdict) = calls("cosh", RUNTIME) else {
            return;
        };
        assert_eq!(verdict, Ok(()));
    }

    #[test]
    fn a_runtime_definition_over_an_allowed_entry_is_allowed() {
        let Some(verdict) = calls("x8_set", RUNTIME) else {
            return;
        };
        assert_eq!(verdict, Ok(()));
    }

    #[test]
    fn a_lookup_entry_is_refused() {
        let Some(verdict) = calls("js_object_get_field_by_name", RUNTIME) else {
            return;
        };
        let why = verdict.unwrap_err();
        assert!(
            why.contains("imports the runtime entry `js_object_get_field_by_name`")
                && why.contains("which reaches program state"),
            "{why}"
        );
    }

    #[test]
    fn a_runtime_definition_that_reaches_a_lookup_entry_is_refused() {
        for callee in ["x8_lookup", "x8_through", "x8_dispatch"] {
            let Some(verdict) = calls(callee, RUNTIME) else {
                return;
            };
            let why = verdict.unwrap_err();
            assert!(
                why.contains(&format!("imports the runtime entry `{callee}`"))
                    && why.contains("reaches the runtime entry `js_object_get_field_by_name`"),
                "{callee}: {why}"
            );
        }
    }

    #[test]
    fn a_runtime_definition_over_storage_is_refused() {
        for callee in ["x8_count", "x8_tls"] {
            let Some(verdict) = calls(callee, RUNTIME) else {
                return;
            };
            let why = verdict.unwrap_err();
            assert!(
                why.contains(&format!("imports the runtime entry `{callee}`"))
                    && why.contains("refers to storage of the runtime"),
                "{callee}: {why}"
            );
        }
    }

    /// A lookup entry defined in the same object as the math name that calls
    /// it is reached without an import: the classification still decides it.
    #[test]
    fn a_math_name_does_not_hide_a_lookup_entry_of_its_own_object() {
        let runtime = [
            "double js_object_get_field_by_name(double o, double k) { return o + k; }
             double acos(double x) { return js_object_get_field_by_name(x, 0); }",
        ];
        let Some(verdict) = calls("acos", &runtime) else {
            return;
        };
        let why = verdict.unwrap_err();
        assert!(
            why.contains("imports the runtime entry `acos`")
                && why.contains("reaches the runtime entry `js_object_get_field_by_name`"),
            "{why}"
        );
    }

    /// A math kernel's bounds check reaches the panic handler, which reads
    /// the panic hook (storage): the process ends there, so it is allowed.
    /// The same storage reached outside the panic handler is refused.
    #[test]
    fn the_panic_handler_ends_the_walk() {
        let handler = "_RNvCseLJZi906U4A_7___rustc17rust_begin_unwind";
        let runtime = [
            format!(
                "void {handler}(void);
                 static const double table[4] = {{1, 2, 3, 4}};
                 double acos(double x) {{
                     unsigned i = (unsigned)x;
                     if (i >= 4) {handler}();
                     return table[i];
                 }}"
            ),
            format!(
                "void (*x8_hook)(void);
                 void {handler}(void) {{ if (x8_hook) x8_hook(); for (;;) {{}} }}
                 double asin(double x) {{ if (x8_hook) x8_hook(); return x; }}"
            ),
        ];
        let runtime: Vec<&str> = runtime.iter().map(|s| s.as_str()).collect();
        let Some(verdict) = calls("acos", &runtime) else {
            return;
        };
        assert_eq!(verdict, Ok(()));
        let Some(verdict) = calls("asin", &runtime) else {
            return;
        };
        let why = verdict.unwrap_err();
        assert!(why.contains("refers to storage of the runtime"), "{why}");
    }

    /// The name decides nothing: a math name whose definition reaches a
    /// lookup entry is refused like any other.
    #[test]
    fn a_math_name_does_not_hide_what_its_definition_reaches() {
        let runtime = [
            "double x8_kernel(double x);
             double acos(double x) { return x8_kernel(x); }",
            "double js_object_get_field_by_name(double, double);
             double x8_kernel(double x) { return js_object_get_field_by_name(x, 0); }",
        ];
        let Some(verdict) = calls("acos", &runtime) else {
            return;
        };
        let why = verdict.unwrap_err();
        assert!(
            why.contains("imports the runtime entry `acos`")
                && why.contains("reaches the runtime entry `js_object_get_field_by_name`"),
            "{why}"
        );
    }

    /// A weak definition is judged by its body. In COFF it is a weak external:
    /// the name has no section, and its default symbol is the body.
    #[test]
    fn a_weak_definition_is_judged_by_its_body() {
        let runtime = ["double js_object_get_field_by_name(double, double);
             __attribute__((weak)) double x8_weak(double x) { return x + 1.0; }
             __attribute__((weak)) double x8_weak_lookup(double o) {
                 return js_object_get_field_by_name(o, 0);
             }"];
        let Some(verdict) = calls("x8_weak", &runtime) else {
            return;
        };
        assert_eq!(verdict, Ok(()));
        let Some(verdict) = calls("x8_weak_lookup", &runtime) else {
            return;
        };
        let why = verdict.unwrap_err();
        assert!(
            why.contains("reaches the runtime entry `js_object_get_field_by_name`"),
            "{why}"
        );
    }

    /// A Windows import library's members are short imports, not objects:
    /// they refer to nothing.
    #[test]
    fn a_dll_import_refers_to_nothing() {
        let names = b"cosh\0ucrtbase.dll\0";
        let mut member = vec![0, 0, 0xff, 0xff, 0, 0, 0x64, 0x86, 0, 0, 0, 0];
        member.extend((names.len() as u32).to_le_bytes());
        // No ordinal; a code import, by name.
        member.extend([0, 0, 4, 0]);
        member.extend(names);
        assert!(is_dll_import(&member));
        assert_eq!(reached_imports(&member), Ok(Default::default()));
        assert!(!is_dll_import(b"not an import"));
    }
}
