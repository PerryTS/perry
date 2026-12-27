//! Shared libraries a Node-API addon loads from other npm packages.
//!
//! An addon's `DT_NEEDED` / `LC_LOAD_DYLIB` entries are resolved at compile
//! time the way the dynamic loader resolves them: through
//! `$ORIGIN`/`@loader_path`-relative `DT_RPATH`, `DT_RUNPATH` and `LC_RPATH`
//! entries. A match inside the project's `node_modules` is shipped with the
//! addon; the sidecar stages it at the same path relative to the addon, so
//! the unchanged search path finds it inside the sidecar.
//! System libraries and paths not relative to the loading object are left to
//! the target system.

use object::read::elf::{ElfFile, FileHeader};
use object::read::macho::{LoadCommandVariant, MachHeader, MachOFile};
use object::{Endianness, elf};
use perry_parser::reads::AskPath;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Component, Path, PathBuf};

/// A library to ship beside an addon. `floor` is the highest directory the
/// loader's search path climbs to reach it; the staged tree must contain it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SharedLibraryDependency {
    pub path: PathBuf,
    pub floor: PathBuf,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Elf,
    MachO,
}

struct Linkage {
    format: Format,
    needed: Vec<String>,
    rpath: Vec<String>,
    runpath: Option<Vec<String>>,
}

/// A search directory, already relative to its object's origin.
#[derive(Clone)]
struct SearchDir {
    dir: PathBuf,
    floor: PathBuf,
}

/// Every library `entry` loads, directly or transitively, that resolves inside
/// the outermost `node_modules` above `package_dir`, including after symlinks
/// resolve. Unreadable or non-ELF / non-Mach-O files are never shipped.
pub(super) fn node_modules_dependencies(
    entry: &Path,
    package_dir: &Path,
) -> Vec<SharedLibraryDependency> {
    let Some(node_modules) = package_dir
        .ancestors()
        .filter(|dir| dir.file_name().is_some_and(|name| name == "node_modules"))
        .last()
    else {
        return Vec::new();
    };
    let Some(project) = node_modules.parent() else {
        return Vec::new();
    };
    let Ok(canonical_node_modules) = node_modules.canonicalize() else {
        return Vec::new();
    };
    let mut found: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
    let mut queue = VecDeque::from([(entry.to_path_buf(), Vec::<SearchDir>::new(), None)]);
    let mut visited = BTreeSet::new();
    while let Some((object, inherited, floor)) = queue.pop_front() {
        if !visited.insert(object.clone()) {
            continue;
        }
        let Some(linkage) = std::fs::read(&object).ok().and_then(|data| linkage(&data)) else {
            continue;
        };
        if let Some(floor) = floor {
            found.entry(object.clone()).or_insert(floor);
        }
        let Some(origin) = object.parent() else {
            continue;
        };
        let expand = |entries: &[String]| -> Vec<SearchDir> {
            entries
                .iter()
                .filter_map(|entry| origin_relative(origin, entry, linkage.format))
                .map(|(dir, floor)| SearchDir { dir, floor })
                .collect()
        };
        let own_rpath = expand(&linkage.rpath);
        let runpath = linkage.runpath.as_deref().map(expand);
        // ELF: a DT_RUNPATH hides the object's DT_RPATH and its loaders'.
        // Mach-O: @rpath searches the LC_RPATHs of the whole load chain.
        let mut search: Vec<SearchDir> = Vec::new();
        let mut inherit: Vec<SearchDir> = inherited.clone();
        if runpath.is_none() {
            search.extend(own_rpath.iter().cloned());
            search.extend(inherited.iter().cloned());
            inherit = own_rpath.iter().cloned().chain(inherited).collect();
        }
        if let Some(runpath) = runpath {
            search.extend(runpath);
        }
        for name in &linkage.needed {
            let candidates: Vec<(PathBuf, PathBuf)> = match linkage.format {
                Format::Elf if !name.contains('/') => search
                    .iter()
                    .map(|dir| (dir.dir.join(name), dir.floor.clone()))
                    .collect(),
                Format::MachO => match name.strip_prefix("@rpath/") {
                    // The suffix is joined verbatim, so `..` would escape the
                    // search directory and the staged tree.
                    Some(rest)
                        if Path::new(rest)
                            .components()
                            .any(|part| !matches!(part, Component::Normal(_))) =>
                    {
                        Vec::new()
                    }
                    Some(rest) => search
                        .iter()
                        .map(|dir| (dir.dir.join(rest), dir.floor.clone()))
                        .collect(),
                    None => origin_relative(origin, name, linkage.format)
                        .into_iter()
                        .collect(),
                },
                Format::Elf => Vec::new(),
            };
            let Some((path, floor)) = candidates.into_iter().find(|(path, _)| path.ask_is_file())
            else {
                continue;
            };
            if !path.starts_with(node_modules)
                || !floor.starts_with(project)
                || !path
                    .canonicalize()
                    .is_ok_and(|real| real.starts_with(&canonical_node_modules))
            {
                continue;
            }
            queue.push_back((path, inherit.clone(), Some(floor)));
        }
    }
    found
        .into_iter()
        .map(|(path, floor)| SharedLibraryDependency { path, floor })
        .collect()
}

/// `$ORIGIN`/`${ORIGIN}` (ELF) or `@loader_path` (Mach-O) followed by a
/// relative path, normalized lexically against `origin`, with the highest
/// directory the walk passes through. Any other entry is not addressable from
/// the shipped tree.
fn origin_relative(origin: &Path, entry: &str, format: Format) -> Option<(PathBuf, PathBuf)> {
    let rest = match format {
        Format::Elf => entry
            .strip_prefix("${ORIGIN}")
            .or_else(|| entry.strip_prefix("$ORIGIN"))?,
        Format::MachO => entry.strip_prefix("@loader_path")?,
    };
    if !(rest.is_empty() || rest.starts_with('/')) {
        return None;
    }
    let mut path = origin.to_path_buf();
    let mut floor = path.clone();
    for component in Path::new(rest.trim_start_matches('/')).components() {
        match component {
            Component::Normal(part) => path.push(part),
            Component::ParentDir => {
                if !path.pop() {
                    return None;
                }
                if floor.starts_with(&path) {
                    floor = path.clone();
                }
            }
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some((path, floor))
}

fn linkage(data: &[u8]) -> Option<Linkage> {
    match object::File::parse(data).ok()? {
        object::File::Elf64(file) => elf_linkage(&file),
        object::File::Elf32(file) => elf_linkage(&file),
        object::File::MachO64(file) => macho_linkage(&file),
        object::File::MachO32(file) => macho_linkage(&file),
        _ => None,
    }
}

fn elf_linkage<'data, Elf: FileHeader<Endian = Endianness>>(
    file: &ElfFile<'data, Elf>,
) -> Option<Linkage> {
    let table = file
        .elf_section_table()
        .dynamic_table(file.endian(), file.data())
        .ok()?;
    let mut linkage = Linkage {
        format: Format::Elf,
        needed: Vec::new(),
        rpath: Vec::new(),
        runpath: None,
    };
    for entry in table.iter() {
        let Ok(value) = table.string(entry) else {
            continue;
        };
        let value = String::from_utf8_lossy(value);
        let split = || {
            value
                .split(':')
                .filter(|part| !part.is_empty())
                .map(str::to_string)
        };
        match entry.tag {
            elf::DT_NEEDED => linkage.needed.push(value.to_string()),
            elf::DT_RPATH => linkage.rpath.extend(split()),
            elf::DT_RUNPATH => linkage.runpath.get_or_insert_with(Vec::new).extend(split()),
            _ => {}
        }
    }
    Some(linkage)
}

fn macho_linkage<'data, Mach: MachHeader<Endian = Endianness>>(
    file: &MachOFile<'data, Mach>,
) -> Option<Linkage> {
    let endian = file.endian();
    let mut linkage = Linkage {
        format: Format::MachO,
        needed: Vec::new(),
        rpath: Vec::new(),
        runpath: None,
    };
    let mut commands = file.macho_load_commands().ok()?;
    while let Ok(Some(command)) = commands.next() {
        let (list, name) = match command.variant() {
            Ok(LoadCommandVariant::Dylib(dylib)) => (&mut linkage.needed, dylib.dylib.name),
            Ok(LoadCommandVariant::Rpath(rpath)) => (&mut linkage.rpath, rpath.path),
            _ => continue,
        };
        if let Ok(value) = command.string(endian, name) {
            list.push(String::from_utf8_lossy(value).to_string());
        }
    }
    Some(linkage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_entries_normalize_lexically_and_report_their_floor() {
        let origin = Path::new("/p/node_modules/@img/sharp/lib");
        assert_eq!(
            origin_relative(origin, "$ORIGIN/../../libvips/lib", Format::Elf),
            Some((
                PathBuf::from("/p/node_modules/@img/libvips/lib"),
                PathBuf::from("/p/node_modules/@img"),
            ))
        );
        assert_eq!(
            origin_relative(origin, "${ORIGIN}/../../../../node_modules/x", Format::Elf),
            Some((PathBuf::from("/p/node_modules/x"), PathBuf::from("/p"),))
        );
        assert_eq!(
            origin_relative(origin, "@loader_path/.", Format::MachO),
            Some((origin.to_path_buf(), origin.to_path_buf()))
        );
        assert_eq!(origin_relative(origin, "$ORIGINAL/x", Format::Elf), None);
        assert_eq!(origin_relative(origin, "/usr/lib", Format::Elf), None);
        assert_eq!(origin_relative(origin, "@loader_path/x", Format::Elf), None);
        assert_eq!(origin_relative(origin, "$ORIGIN/x", Format::MachO), None);
    }

    #[test]
    fn non_object_entries_have_no_dependencies() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("node_modules/demo");
        std::fs::create_dir_all(&package).unwrap();
        let entry = package.join("demo.node");
        std::fs::write(&entry, b"native payload").unwrap();
        assert!(node_modules_dependencies(&entry, &package).is_empty());
    }
}
