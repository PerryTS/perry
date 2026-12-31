//! Read addon import names without requiring a named dylib for every symbol.

use anyhow::{Context, Result};
use object::Object;
use object::endian::LittleEndian as LE;
use object::read::elf::{Dyn, ElfFile, FileHeader};
use object::read::macho::{MachHeader, MachOFile, Nlist};
use object::read::pe::{ImageNtHeaders, ImageThunkData, PeFile};
use perry_runtime_manifest::{NodeApiReach, node_api_host_symbols, node_api_import_reach};
use std::collections::BTreeSet;

/// What an addon binary reaches: a native addon reaches what its Node-API
/// imports reach (the marks of `node_api_host_symbols.txt`). Its import
/// table is its complete reach unless it can find code the table does not
/// name, so it is also open ([`NodeApiReach::World`]) when it
/// - imports a run-time symbol lookup or library load (`dlsym`, `dlopen`):
///   any host export is one call away. A PE file imports `GetProcAddress` for
///   its C runtime alone, so there the names in its text count instead
///   ([`node_api_imports`]), and the host refuses every other name;
/// - links a library that is neither the host nor the system's: that
///   library's own imports are not read here.
pub fn addon_reach(file: &object::File<'_>) -> Result<BTreeSet<NodeApiReach>> {
    let mut reach = node_api_imports(file)?
        .iter()
        .filter_map(|name| node_api_import_reach(name))
        .collect::<BTreeSet<_>>();
    if pe_data(file).is_none() && looks_symbols_up(file)? {
        reach.insert(NodeApiReach::World);
    }
    if links_foreign_library(file)? {
        reach.insert(NodeApiReach::World);
    }
    Ok(reach)
}

/// The Node-API symbols the addon imports, and for a PE file that can look a
/// symbol up also those its text names. For a closed addon they are all the
/// host has to export (an open one can look any export up at run time).
pub fn node_api_imports(file: &object::File<'_>) -> Result<BTreeSet<String>> {
    let mut names = plain_import_names(file)?
        .into_iter()
        .filter(|name| is_node_api(name))
        .collect::<BTreeSet<_>>();
    if let Some(data) = pe_data(file)
        && looks_symbols_up(file)?
    {
        names.extend(node_api_names_in(data));
    }
    Ok(names)
}

fn looks_symbols_up(file: &object::File<'_>) -> Result<bool> {
    Ok(plain_import_names(file)?
        .iter()
        .any(|name| runtime_symbol_lookup(name)))
}

fn pe_data<'data>(file: &object::File<'data>) -> Option<&'data [u8]> {
    match file {
        object::File::Pe32(file) => Some(file.data()),
        object::File::Pe64(file) => Some(file.data()),
        _ => None,
    }
}

/// The inventory names that occur in `data`. Rust puts texts next to each
/// other without a terminator, so a name need not end where the text does.
fn node_api_names_in(data: &[u8]) -> BTreeSet<String> {
    (0..data.len())
        .map(|at| &data[at..])
        .filter(|text| text.starts_with(b"napi_") || text.starts_with(b"node_api_"))
        .flat_map(|text| node_api_host_symbols().filter(|name| text.starts_with(name.as_bytes())))
        .map(str::to_string)
        .collect()
}

fn is_node_api(name: &str) -> bool {
    name.starts_with("napi_") || name.starts_with("node_api_")
}

/// Import names as C spells them: Mach-O decorates C names with `_`; ELF
/// may carry `@VERSION`.
fn plain_import_names(file: &object::File<'_>) -> Result<Vec<String>> {
    Ok(imported_symbol_names(file)?
        .into_iter()
        .map(|name| {
            let name = String::from_utf8_lossy(name);
            let name = name.trim_start_matches('_');
            name.split('@').next().unwrap_or_default().to_string()
        })
        .collect())
}

fn runtime_symbol_lookup(name: &str) -> bool {
    matches!(
        name,
        "dlsym"
            | "dlvsym"
            | "dlopen"
            | "dlmopen"
            | "NSLookupSymbolInImage"
            | "NSAddressOfSymbol"
            | "GetProcAddress"
            | "LoadLibraryA"
            | "LoadLibraryW"
            | "LoadLibraryExA"
            | "LoadLibraryExW"
            | "LdrLoadDll"
            | "LdrGetProcedureAddress"
    )
}

/// Does the addon link a library other than the host and the system's?
fn links_foreign_library(file: &object::File<'_>) -> Result<bool> {
    match file {
        object::File::Elf32(file) => elf_links_foreign_library(file),
        object::File::Elf64(file) => elf_links_foreign_library(file),
        object::File::MachO32(file) => macho_links_foreign_library(file),
        object::File::MachO64(file) => macho_links_foreign_library(file),
        _ => {
            // PE names the library of every import. The host is the library
            // the Node-API imports come from.
            let imports = named_imports(file)?;
            let host = imports
                .iter()
                .filter(|(_, name)| {
                    let name = String::from_utf8_lossy(name);
                    let name = name.trim_start_matches('_');
                    name.starts_with("napi_") || name.starts_with("node_api_")
                })
                .map(|(library, _)| library.to_ascii_lowercase())
                .collect::<BTreeSet<_>>();
            Ok(imports.iter().any(|(library, _)| {
                let library = library.to_ascii_lowercase();
                !host.contains(&library) && !windows_system_library(&library)
            }))
        }
    }
}

fn elf_links_foreign_library<Elf: FileHeader<Endian = object::Endianness>>(
    file: &ElfFile<'_, Elf>,
) -> Result<bool> {
    let endian = file.endian();
    let sections = file.elf_section_table();
    // A shared object without a dynamic section is not one the loader reads
    // the way it is read here.
    let Some((dynamic, strings_index)) = sections.dynamic(endian, file.data())? else {
        return Ok(true);
    };
    let strings = sections.strings(endian, file.data(), strings_index)?;
    for entry in dynamic {
        if entry.tag(endian) == object::elf::DT_NEEDED {
            let library = entry.string(endian, strings)?;
            if !elf_system_library(&String::from_utf8_lossy(library)) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn macho_links_foreign_library<M: MachHeader>(file: &MachOFile<'_, M>) -> Result<bool> {
    let endian = file.endian();
    let mut commands = file.macho_load_commands()?;
    while let Some(command) = commands.next()? {
        if let Some(dylib) = command.dylib()? {
            let path = command.string(endian, dylib.dylib.name)?;
            let path = String::from_utf8_lossy(path);
            if !path.starts_with("/usr/lib/") && !path.starts_with("/System/Library/") {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn elf_system_library(soname: &str) -> bool {
    [
        "libc.so",
        "libm.so",
        "libdl.so",
        "libpthread.so",
        "librt.so",
        "libutil.so",
        "libresolv.so",
        "libgcc_s.so",
        "libatomic.so",
        "libstdc++.so",
        "libc++.so",
        "libc++abi.so",
        "ld-linux",
        "ld-musl",
        "libc.musl",
    ]
    .iter()
    .any(|prefix| soname.starts_with(prefix))
}

fn windows_system_library(dll: &[u8]) -> bool {
    let dll = String::from_utf8_lossy(dll);
    ["api-ms-win-", "ext-ms-", "vcruntime", "msvcp", "ucrtbase"]
        .iter()
        .any(|prefix| dll.starts_with(prefix))
        || matches!(
            dll.as_ref(),
            "kernel32.dll"
                | "kernelbase.dll"
                | "ntdll.dll"
                | "msvcrt.dll"
                | "advapi32.dll"
                | "user32.dll"
                | "shell32.dll"
                | "ole32.dll"
                | "oleaut32.dll"
                | "userenv.dll"
                | "ws2_32.dll"
                | "bcrypt.dll"
                | "bcryptprimitives.dll"
                | "crypt32.dll"
                | "secur32.dll"
                | "ncrypt.dll"
                | "psapi.dll"
                | "iphlpapi.dll"
                | "dbghelp.dll"
                | "shlwapi.dll"
                | "synchronization.dll"
        )
}

/// Mach-O dynamic-lookup and executable ordinals refer to the loading host,
/// not entries in the dylib table. `object::File::imports` in object 0.37
/// rejects those ordinals. Read the same declared import-symbol range without
/// resolving libraries; PE/ELF retain their normal import-table handling.
pub fn imported_symbol_names<'data>(file: &object::File<'data>) -> Result<Vec<&'data [u8]>> {
    match file {
        object::File::MachO32(file) => macho_import_names(file),
        object::File::MachO64(file) => macho_import_names(file),
        _ => Ok(named_imports(file)?
            .into_iter()
            .map(|(_, name)| name)
            .collect()),
    }
}

/// `(library, name)` of every import made by name, a PE file's delay-loaded
/// ones too: node-gyp delay-loads the host. Ordinal imports are skipped.
fn named_imports<'data>(file: &object::File<'data>) -> Result<Vec<(&'data [u8], &'data [u8])>> {
    let mut imports = Vec::new();
    for import in file.imports()? {
        let import = import?;
        if let object::NameOrOrdinal::Name(name) = import.name() {
            imports.push((import.library(), name));
        }
    }
    match file {
        object::File::Pe32(file) => delayed_imports(file, &mut imports)?,
        object::File::Pe64(file) => delayed_imports(file, &mut imports)?,
        _ => {}
    }
    Ok(imports)
}

fn delayed_imports<'data, Pe: ImageNtHeaders>(
    file: &PeFile<'data, Pe>,
    imports: &mut Vec<(&'data [u8], &'data [u8])>,
) -> Result<()> {
    let Some(table) = file
        .data_directories()
        .delay_load_import_table(file.data(), &file.section_table())?
    else {
        return Ok(());
    };
    let mut libraries = table.descriptors()?;
    while let Some(library) = libraries.next()? {
        let name = table.name(library.dll_name_rva.get(LE))?;
        let mut thunks = table.thunks(library.import_name_table_rva.get(LE))?;
        while let Some(thunk) = thunks.next::<Pe>()? {
            if !thunk.is_ordinal() {
                imports.push((name, table.hint_name(thunk.address())?.1));
            }
        }
    }
    Ok(())
}

fn macho_import_names<'data, M: MachHeader>(
    file: &MachOFile<'data, M>,
) -> Result<Vec<&'data [u8]>> {
    let endian = file.endian();
    let symbols = file.macho_symbol_table();
    let mut commands = file.macho_load_commands()?;
    let mut names = Vec::new();
    while let Some(command) = commands.next()? {
        if let Some(table) = command.dysymtab()? {
            let start = table.iundefsym.get(endian) as usize;
            let count = table.nundefsym.get(endian) as usize;
            let end = start
                .checked_add(count)
                .context("Mach-O import symbol range overflow")?;
            // Use LC_DYSYMTAB rather than ObjectSymbol::is_undefined: the
            // declared range also includes prebound undefined symbols.
            for index in start..end {
                names.push(
                    symbols
                        .symbol(object::SymbolIndex(index))?
                        .name(endian, symbols.strings())?,
                );
            }
        }
    }
    Ok(names)
}
