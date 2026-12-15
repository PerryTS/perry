//! Lazy binding for the shared-library functions a native glibc x86_64
//! executable calls, in the one link perry runs.
//!
//! Rust objects (rustc's x86_64 default is `-Z plt=no`, the prebuilt std too)
//! call an imported function as `call *name@GOTPCREL(%rip)`. A linker relaxes
//! that only for a symbol defined in the output, so every libc/libm function
//! the program references keeps a GOT slot with an `R_X86_64_GLOB_DAT`
//! relocation, and ld.so looks each one up before `main`, whether or not it is
//! ever called (Freehand: 229 lookups, ~550 instructions each).
//!
//! The link wraps those functions (`-Wl,--wrap=name`) and adds one object
//! holding a hidden stub per wrapped name, each in its own section:
//!
//! ```text
//! __wrap_name: endbr64; jmp __real_name@PLT
//! ```
//!
//! Every reference to `name` becomes a reference to `__wrap_name`, which the
//! output defines, so the linker turns each `call *name@GOTPCREL` into a direct
//! call to the stub, and the stub reaches the library through an ordinary PLT
//! slot (`R_X86_64_JUMP_SLOT`), bound on its first call. `__real_name` is the
//! plain name: the linker binds it to the same library and version as an
//! unwrapped reference. No stub name exists in any library, so
//! `--gc-sections` drops the stub of a function only dead code called, and
//! the executable imports exactly the functions it imported before. (A stub
//! that defines `name` itself would not do: GNU ld keeps every regular
//! definition of a name a linked shared library also defines, and its import
//! with it.) Hidden means never exported: shared libraries, plugins and
//! Node-API addons never bind to a stub, and `LD_PRELOAD` interposition still
//! works (the PLT resolves through the normal lookup scope). `LD_BIND_NOW=1`
//! or a user `-z now` binds everything at start again (correct, just slower).
//!
//! What is wrapped is decided before the link, from the symbols the link's
//! inputs already have to be scanned for (`symbol_stubs`): a name some input
//! references strongly, that no input references weakly or defines, and that
//! a shared library the link names with `-l` defines as a function. The
//! libraries are this process's own: a native link resolves against this
//! host's C library (as `glibc_version` reads it). Left as they are: data
//! imports (`stdout`, `environ`: the code reads the object's address from the
//! GOT), weakly referenced functions (their address may be null, which only
//! the GOT can say; a wrapped weak reference would bind to the stub), names
//! the program defines itself, and whatever only the driver's own inputs
//! (`crt1.o`'s `__libc_start_main`, libgcc) reference. The dynamic linker is
//! never named with `-l`, so `__tls_get_addr`, whose TLS relaxation needs its
//! real name, is never wrapped.
use std::collections::{BTreeSet, HashSet};
use std::ffi::OsStr;

/// The shared libraries this process has loaded, in load order: the `-l` name
/// of each (`c` for `libc.so.6`) with the functions it defines at their default
/// version. Empty off a linux-gnu x86_64 host.
struct HostLibraries {
    libraries: Vec<(String, HashSet<String>)>,
    functions: HashSet<String>,
}

fn host_libraries() -> &'static HostLibraries {
    static HOST: std::sync::OnceLock<HostLibraries> = std::sync::OnceLock::new();
    HOST.get_or_init(|| {
        let mut libraries = Vec::new();
        for path in loaded_objects() {
            let Some(name) = link_name(&path) else { continue };
            let Ok(data) = std::fs::read(&path) else { continue };
            let Ok(functions) = defined_functions(&data) else { continue };
            libraries.push((name.to_string(), functions));
        }
        let functions = libraries
            .iter()
            .flat_map(|(_, f)| f.iter().cloned())
            .collect();
        HostLibraries {
            libraries,
            functions,
        }
    })
}

/// The paths of the shared objects loaded into this process.
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
fn loaded_objects() -> Vec<std::path::PathBuf> {
    unsafe extern "C" fn visit(
        info: *mut libc::dl_phdr_info,
        _size: libc::size_t,
        data: *mut libc::c_void,
    ) -> libc::c_int {
        // SAFETY: `data` is the `Vec` passed below; `info` is valid for this call.
        let (paths, info) = unsafe { (&mut *(data as *mut Vec<std::path::PathBuf>), &*info) };
        if !info.dlpi_name.is_null() {
            // SAFETY: ld.so hands a NUL-terminated name.
            let name = unsafe { std::ffi::CStr::from_ptr(info.dlpi_name) };
            if !name.to_bytes().is_empty() {
                use std::os::unix::ffi::OsStrExt;
                paths.push(OsStr::from_bytes(name.to_bytes()).into());
            }
        }
        0
    }
    let mut paths: Vec<std::path::PathBuf> = Vec::new();
    // SAFETY: `visit` only reads `info` and pushes onto `paths` during the call.
    unsafe { libc::dl_iterate_phdr(Some(visit), &mut paths as *mut _ as *mut libc::c_void) };
    paths
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")))]
fn loaded_objects() -> Vec<std::path::PathBuf> {
    Vec::new()
}

/// The `-l` name of a shared library file: `c` for `libc.so.6`, `m` for
/// `libm.so`. `None` for anything else (`ld-linux-x86-64.so.2`).
fn link_name(path: &std::path::Path) -> Option<&str> {
    let file = path.file_name()?.to_str()?.strip_prefix("lib")?;
    let (name, rest) = file.split_once(".so")?;
    (!name.is_empty() && (rest.is_empty() || rest.starts_with('.'))).then_some(name)
}

/// The functions a 64-bit ELF shared library defines at their default version:
/// `.dynsym` entries that are defined, global or weak, `STT_FUNC` or
/// `STT_GNU_IFUNC`, and not hidden versions (an unversioned reference never
/// binds to `name@VER`, only to `name@@VER`).
fn defined_functions(data: &[u8]) -> anyhow::Result<HashSet<String>> {
    use object::elf;
    use object::read::elf::{FileHeader, Sym};
    use object::read::SymbolIndex;
    let header = elf::FileHeader64::<object::Endianness>::parse(data)?;
    let endian = header.endian()?;
    let sections = header.sections(endian, data)?;
    let symbols = sections.symbols(endian, data, elf::SHT_DYNSYM)?;
    let versions = sections.versions(endian, data)?;
    let mut functions = HashSet::new();
    for (index, sym) in symbols.iter().enumerate() {
        if sym.st_shndx(endian) == elf::SHN_UNDEF
            || !matches!(sym.st_type(), elf::STT_FUNC | elf::STT_GNU_IFUNC)
            || !matches!(sym.st_bind(), elf::STB_GLOBAL | elf::STB_WEAK)
        {
            continue;
        }
        if let Some(versions) = &versions {
            let versym = versions.version_index(endian, SymbolIndex(index));
            if versym.is_hidden() || versym.is_local() {
                continue;
            }
        }
        if let Ok(name) = std::str::from_utf8(sym.name(endian, symbols.strings())?) {
            if !name.is_empty() {
                functions.insert(name.to_string());
            }
        }
    }
    Ok(functions)
}

/// Whether a link for `target` may bind lazily: a native glibc link on a
/// linux-gnu x86_64 host (the link itself also checks that it builds an
/// executable).
pub(crate) fn applies(target: Option<&str>) -> bool {
    cfg!(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))
        && matches!(target, None | Some("linux"))
}

/// Whether a shared library this process has loaded defines `name` as a
/// function: the cheap first test the input scan applies to every symbol.
pub(crate) fn is_host_function(name: &str) -> bool {
    host_libraries().functions.contains(name)
}

/// The names to wrap: `candidates` (strongly referenced, never weakly, not
/// defined by an input) that a host library the link names with `-l<name>`
/// defines as a function. Sorted, so the link line is the same every time.
pub(super) fn wrapped_functions<'a>(
    candidates: &BTreeSet<String>,
    link_args: impl Iterator<Item = &'a OsStr>,
) -> Vec<String> {
    let named: HashSet<&str> = link_args
        .filter_map(|arg| arg.to_str()?.strip_prefix("-l"))
        .collect();
    let libraries: Vec<&HashSet<String>> = host_libraries()
        .libraries
        .iter()
        .filter(|(name, _)| named.contains(name.as_str()))
        .map(|(_, functions)| functions)
        .collect();
    candidates
        .iter()
        // `-Wl,` splits its argument at commas
        .filter(|name| !name.contains(','))
        .filter(|name| libraries.iter().any(|f| f.contains(name.as_str())))
        .cloned()
        .collect()
}

/// The `-Wl,--wrap=name` link arguments for `names`.
pub(super) fn wrap_args(names: &[String]) -> Vec<String> {
    names.iter().map(|n| format!("-Wl,--wrap={n}")).collect()
}

/// The stub object for `names`: an x86_64 ELF relocatable object with, per
/// name, a section `.text.__wrap_<name>` holding the hidden function
/// `__wrap_<name>` (`endbr64; jmp __real_<name>@PLT`), and an `.eh_frame` entry
/// for each stub. Written directly: no assembler runs per compile.
pub(super) fn stub_object(names: &[String]) -> anyhow::Result<Vec<u8>> {
    const STUB: [u8; 9] = [0xf3, 0x0f, 0x1e, 0xfa, 0xe9, 0, 0, 0, 0];
    // CIE: version 1, "zR", code align 1, data align -8, return address r16,
    // FDE pointers pc-relative sdata4; CFA = rsp + 8, return address at CFA - 8.
    const CIE: [u8; 24] = [
        20, 0, 0, 0, 0, 0, 0, 0, 1, b'z', b'R', 0, 1, 0x78, 16, 1, 0x1b, 0x0c, 7, 8, 0x90, 1,
        0, 0,
    ];
    const FDE_LEN: usize = 24;
    const R_X86_64_PC32: u32 = 2;
    const R_X86_64_PLT32: u32 = 4;
    let n = names.len();
    // sections: null, n texts, n relas, .eh_frame, .rela.eh_frame,
    // .note.GNU-stack, .symtab, .strtab, .shstrtab
    let section_count = 2 * n + 7;
    anyhow::ensure!(
        section_count < 0xff00,
        "{n} lazy-import stubs need extended section numbering"
    );
    let text = |i: usize| 1 + i;
    let rela = |i: usize| 1 + n + i;
    let eh_frame = 2 * n + 1;
    let rela_eh_frame = eh_frame + 1;
    let note = eh_frame + 2;
    let symtab = eh_frame + 3;
    let strtab = eh_frame + 4;
    let shstrtab = eh_frame + 5;
    // symbols: null, n section symbols (local), n `__wrap_`, n `__real_`
    let section_sym = |i: usize| (1 + i) as u64;
    let real_sym = |i: usize| (1 + 2 * n + i) as u64;

    let mut shstr = vec![0u8];
    let add_name = |table: &mut Vec<u8>, s: &str| {
        let at = table.len() as u32;
        table.extend_from_slice(s.as_bytes());
        table.push(0);
        at
    };
    // `.rela.text.__wrap_x` ends with `.text.__wrap_x`: one string serves both.
    let mut rela_names = Vec::with_capacity(n);
    for name in names {
        rela_names.push(add_name(&mut shstr, &format!(".rela.text.__wrap_{name}")));
    }
    let eh_frame_name = add_name(&mut shstr, ".rela.eh_frame");
    let note_name = add_name(&mut shstr, ".note.GNU-stack");
    let symtab_name = add_name(&mut shstr, ".symtab");
    let strtab_name = add_name(&mut shstr, ".strtab");
    let shstrtab_name = add_name(&mut shstr, ".shstrtab");

    let mut strs = vec![0u8];
    let mut wrap_names = Vec::with_capacity(n);
    let mut real_names = Vec::with_capacity(n);
    for name in names {
        wrap_names.push(add_name(&mut strs, &format!("__wrap_{name}")));
        real_names.push(add_name(&mut strs, &format!("__real_{name}")));
    }

    let mut out = vec![0u8; 64];
    let align = |out: &mut Vec<u8>, to: usize| out.resize(out.len().div_ceil(to) * to, 0);
    // (offset, size) of each section's contents
    let mut place = vec![(0u64, 0u64); section_count];
    for i in 0..n {
        align(&mut out, 16);
        place[text(i)] = (out.len() as u64, STUB.len() as u64);
        out.extend_from_slice(&STUB);
    }
    let rela_entry = |out: &mut Vec<u8>, offset: u64, sym: u64, kind: u32, addend: i64| {
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(&((sym << 32) | u64::from(kind)).to_le_bytes());
        out.extend_from_slice(&addend.to_le_bytes());
    };
    for i in 0..n {
        align(&mut out, 8);
        place[rela(i)] = (out.len() as u64, 24);
        rela_entry(&mut out, 5, real_sym(i), R_X86_64_PLT32, -4);
    }
    align(&mut out, 8);
    let eh_start = out.len();
    out.extend_from_slice(&CIE);
    for _ in 0..n {
        let at = out.len() - eh_start;
        out.extend_from_slice(&20u32.to_le_bytes());
        out.extend_from_slice(&((at + 4) as u32).to_le_bytes()); // back to the CIE
        out.extend_from_slice(&0u32.to_le_bytes()); // pc_begin (relocated)
        out.extend_from_slice(&(STUB.len() as u32).to_le_bytes());
        out.extend_from_slice(&[0; 8]); // augmentation length 0, DW_CFA_nop
        debug_assert_eq!(out.len() - eh_start - at, FDE_LEN);
    }
    place[eh_frame] = (eh_start as u64, (out.len() - eh_start) as u64);
    align(&mut out, 8);
    place[rela_eh_frame] = (out.len() as u64, 24 * n as u64);
    for i in 0..n {
        let pc_begin = (CIE.len() + FDE_LEN * i + 8) as u64;
        rela_entry(&mut out, pc_begin, section_sym(i), R_X86_64_PC32, 0);
    }
    place[note] = (out.len() as u64, 0);
    align(&mut out, 8);
    let sym_start = out.len();
    let symbol = |out: &mut Vec<u8>, name: u32, info: u8, other: u8, shndx: u16, size: u64| {
        out.extend_from_slice(&name.to_le_bytes());
        out.push(info);
        out.push(other);
        out.extend_from_slice(&shndx.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
    };
    const STB_LOCAL_SECTION: u8 = 3; // STB_LOCAL << 4 | STT_SECTION
    const STB_GLOBAL_FUNC: u8 = (1 << 4) | 2;
    const STB_GLOBAL_NOTYPE: u8 = 1 << 4;
    const STV_HIDDEN: u8 = 2;
    symbol(&mut out, 0, 0, 0, 0, 0);
    for i in 0..n {
        symbol(&mut out, 0, STB_LOCAL_SECTION, 0, text(i) as u16, 0);
    }
    for i in 0..n {
        let size = STUB.len() as u64;
        symbol(&mut out, wrap_names[i], STB_GLOBAL_FUNC, STV_HIDDEN, text(i) as u16, size);
    }
    for &name in &real_names {
        symbol(&mut out, name, STB_GLOBAL_NOTYPE, 0, 0, 0);
    }
    place[symtab] = (sym_start as u64, (out.len() - sym_start) as u64);
    place[strtab] = (out.len() as u64, strs.len() as u64);
    out.extend_from_slice(&strs);
    place[shstrtab] = (out.len() as u64, shstr.len() as u64);
    out.extend_from_slice(&shstr);
    align(&mut out, 8);
    let shoff = out.len() as u64;

    // section headers
    let header = |out: &mut Vec<u8>,
                  name: u32,
                  kind: u32,
                  flags: u64,
                  (offset, size): (u64, u64),
                  link: u32,
                  info: u32,
                  align: u64,
                  entsize: u64| {
        out.extend_from_slice(&name.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes()); // sh_addr
        out.extend_from_slice(&offset.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&link.to_le_bytes());
        out.extend_from_slice(&info.to_le_bytes());
        out.extend_from_slice(&align.to_le_bytes());
        out.extend_from_slice(&entsize.to_le_bytes());
    };
    const SHT_PROGBITS: u32 = 1;
    const SHT_SYMTAB: u32 = 2;
    const SHT_STRTAB: u32 = 3;
    const SHT_RELA: u32 = 4;
    const SHF_ALLOC: u64 = 2;
    const SHF_EXECINSTR: u64 = 4;
    const SHF_INFO_LINK: u64 = 0x40;
    header(&mut out, 0, 0, 0, (0, 0), 0, 0, 0, 0);
    for i in 0..n {
        let flags = SHF_ALLOC | SHF_EXECINSTR;
        header(&mut out, rela_names[i] + 5, SHT_PROGBITS, flags, place[text(i)], 0, 0, 16, 0);
    }
    for i in 0..n {
        let (link, info) = (symtab as u32, text(i) as u32);
        header(&mut out, rela_names[i], SHT_RELA, SHF_INFO_LINK, place[rela(i)], link, info, 8, 24);
    }
    let (link, info) = (symtab as u32, eh_frame as u32);
    header(&mut out, eh_frame_name + 5, SHT_PROGBITS, SHF_ALLOC, place[eh_frame], 0, 0, 8, 0);
    header(&mut out, eh_frame_name, SHT_RELA, SHF_INFO_LINK, place[rela_eh_frame], link, info, 8, 24);
    header(&mut out, note_name, SHT_PROGBITS, 0, place[note], 0, 0, 1, 0);
    let first_global = (1 + n) as u32;
    header(&mut out, symtab_name, SHT_SYMTAB, 0, place[symtab], strtab as u32, first_global, 8, 24);
    header(&mut out, strtab_name, SHT_STRTAB, 0, place[strtab], 0, 0, 1, 0);
    header(&mut out, shstrtab_name, SHT_STRTAB, 0, place[shstrtab], 0, 0, 1, 0);

    // ELF header: ELF64, little endian, ET_REL, EM_X86_64
    let mut h = Vec::with_capacity(64);
    h.extend_from_slice(&[0x7f, b'E', b'L', b'F', 2, 1, 1, 0]);
    h.extend_from_slice(&[0; 8]);
    h.extend_from_slice(&1u16.to_le_bytes()); // ET_REL
    h.extend_from_slice(&62u16.to_le_bytes()); // EM_X86_64
    h.extend_from_slice(&1u32.to_le_bytes()); // EV_CURRENT
    h.extend_from_slice(&0u64.to_le_bytes()); // e_entry
    h.extend_from_slice(&0u64.to_le_bytes()); // e_phoff
    h.extend_from_slice(&shoff.to_le_bytes());
    h.extend_from_slice(&0u32.to_le_bytes()); // e_flags
    h.extend_from_slice(&64u16.to_le_bytes()); // e_ehsize
    h.extend_from_slice(&0u16.to_le_bytes()); // e_phentsize
    h.extend_from_slice(&0u16.to_le_bytes()); // e_phnum
    h.extend_from_slice(&64u16.to_le_bytes()); // e_shentsize
    h.extend_from_slice(&(section_count as u16).to_le_bytes());
    h.extend_from_slice(&(shstrtab as u16).to_le_bytes());
    out[..64].copy_from_slice(&h);
    Ok(out)
}

/// A copy of a link `Command` (program, arguments, environment, working
/// directory) with `first` as its first input.
pub(super) fn with_first_input(
    cmd: &std::process::Command,
    first: &std::path::Path,
) -> std::process::Command {
    let mut new_cmd = std::process::Command::new(cmd.get_program());
    new_cmd.arg(first);
    new_cmd.args(cmd.get_args());
    for (key, val) in cmd.get_envs() {
        match val {
            Some(v) => {
                new_cmd.env(key, v);
            }
            None => {
                new_cmd.env_remove(key);
            }
        }
    }
    if let Some(cwd) = cmd.get_current_dir() {
        new_cmd.current_dir(cwd);
    }
    new_cmd
}

#[cfg(test)]
mod tests {
    use super::*;
    use object::{Object, ObjectSection, ObjectSymbol, RelocationTarget};

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn stub_object_holds_one_hidden_wrap_per_name_jumping_to_real() {
        let bytes = stub_object(&names(&["memcpy", "sin"])).unwrap();
        let file = object::File::parse(&*bytes).unwrap();
        assert_eq!(file.architecture(), object::Architecture::X86_64);
        assert_eq!(file.kind(), object::ObjectKind::Relocatable);
        for name in ["memcpy", "sin"] {
            let section = file
                .section_by_name(&format!(".text.__wrap_{name}"))
                .unwrap();
            assert_eq!(
                section.data().unwrap(),
                &[0xf3, 0x0f, 0x1e, 0xfa, 0xe9, 0, 0, 0, 0]
            );
            let wrap = file.symbol_by_name(&format!("__wrap_{name}")).unwrap();
            assert!(wrap.is_global() && wrap.is_definition());
            assert_eq!(wrap.kind(), object::SymbolKind::Text);
            assert_eq!(wrap.section_index(), Some(section.index()));
            assert_eq!(wrap.size(), 9);
            match wrap.flags() {
                object::SymbolFlags::Elf { st_other, .. } => assert_eq!(st_other.0 & 3, 2, "hidden"),
                other => panic!("{other:?}"),
            }
            let relocs: Vec<_> = section.relocations().collect();
            assert_eq!(relocs.len(), 1);
            let (offset, reloc) = &relocs[0];
            assert_eq!(*offset, 5);
            assert_eq!(reloc.addend(), -4);
            assert_eq!(
                reloc.flags(),
                object::RelocationFlags::Elf { r_type: object::elf::R_X86_64_PLT32 }
            );
            let RelocationTarget::Symbol(target) = reloc.target() else {
                panic!("{reloc:?}")
            };
            let target = file.symbol_by_index(target).unwrap();
            assert_eq!(target.name().unwrap(), format!("__real_{name}"));
            assert!(target.is_undefined());
        }
        // one CIE + one FDE per stub, each FDE relocated to its stub's section
        let eh = file.section_by_name(".eh_frame").unwrap();
        assert_eq!(eh.size(), 24 + 2 * 24);
        let relocs: Vec<_> = eh.relocations().collect();
        assert_eq!(relocs.len(), 2);
        for (i, (offset, reloc)) in relocs.iter().enumerate() {
            assert_eq!(*offset, (24 + 24 * i + 8) as u64);
            let RelocationTarget::Symbol(target) = reloc.target() else {
                panic!("{reloc:?}")
            };
            let target = file.symbol_by_index(target).unwrap();
            assert_eq!(target.kind(), object::SymbolKind::Section);
            let text = file.section_by_index(target.section_index().unwrap()).unwrap();
            assert_eq!(text.name().unwrap(), format!(".text.__wrap_{}", ["memcpy", "sin"][i]));
        }
        assert!(file.section_by_name(".note.GNU-stack").is_some());
    }

    #[test]
    fn link_names_of_shared_libraries() {
        fn name(p: &str) -> Option<&str> {
            link_name(std::path::Path::new(p))
        }
        assert_eq!(name("/lib/x86_64-linux-gnu/libc.so.6"), Some("c"));
        assert_eq!(name("/usr/lib/libm.so"), Some("m"));
        assert_eq!(name("libstdc++.so.6.0.33"), Some("stdc++"));
        assert_eq!(name("/lib64/ld-linux-x86-64.so.2"), None);
        assert_eq!(name("libfoo.sox"), None);
        assert_eq!(name("liba.a"), None);
    }

    #[test]
    fn wrap_args_one_per_name() {
        assert_eq!(
            wrap_args(&names(&["malloc", "sin"])),
            ["-Wl,--wrap=malloc", "-Wl,--wrap=sin"]
        );
    }

    /// The test binary is a dynamically linked glibc executable: its libc and
    /// libm functions are host functions, libc's data objects are not, and only
    /// the libraries the link names count.
    #[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
    #[test]
    fn host_functions_come_from_the_libraries_the_link_names() {
        assert!(is_host_function("malloc") && is_host_function("memcpy"));
        assert!(!is_host_function("stdout") && !is_host_function("environ"));
        // the dynamic linker is never a `-l` library
        let candidates: BTreeSet<String> =
            names(&["malloc", "memcpy", "__tls_get_addr", "not_a_libc_function", "stdout"])
                .into_iter()
                .collect();
        let args = ["-o", "x", "-lc"].map(OsStr::new);
        assert_eq!(wrapped_functions(&candidates, args.into_iter()), ["malloc", "memcpy"]);
        let none = ["-o", "x"].map(OsStr::new);
        assert!(wrapped_functions(&candidates, none.into_iter()).is_empty());
    }

    /// End to end on the host toolchain: a C program calling libc through the
    /// GOT (`-fno-plt`, as rustc does) binds those functions eagerly
    /// (`GLOB_DAT`). Linked once with the wraps and the stub object they are
    /// lazy PLT slots (`JUMP_SLOT`); the program imports exactly the same
    /// symbols, a function only dead code calls is still not imported, a weakly
    /// referenced function and a libc name the program defines itself are left
    /// alone, and the output is the same.
    #[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
    #[test]
    fn one_link_turns_got_calls_into_lazy_plt_calls_and_imports_the_same() {
        use std::process::Command;
        let dir = std::env::temp_dir().join(format!("perry-lazy-imports-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("p.c");
        std::fs::write(
            &src,
            "#include <stdio.h>\n#include <string.h>\n#include <stdlib.h>\n#include <math.h>\n\
             extern int gettid(void) __attribute__((weak));\n\
             double cbrt(double x) { return x; }\n\
             void *dead(int n) { return calloc(n, 1); }\n\
             int main(int c, char **v) { char *p = malloc(64); strcpy(p, v[0]);\n\
             printf(\"%d %.3f %.1f %d\\n\", strlen(p) > 0, sqrt((double)c + 3.0), cbrt(2.0),\n\
             gettid ? gettid() > 0 : 1);\n\
             free(p); return 0; }\n",
        )
        .unwrap();
        let obj = dir.join("p.o");
        let compiled = Command::new("cc")
            .args(["-O1", "-U_FORTIFY_SOURCE", "-D_FORTIFY_SOURCE=0", "-fno-plt", "-fno-builtin", "-ffunction-sections", "-c"])
            .arg(&src)
            .arg("-o")
            .arg(&obj)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !compiled {
            eprintln!("no host cc; skipped");
            return;
        }
        let link = |exe: &std::path::Path, extra: &[String], stubs: Option<&std::path::Path>| {
            let mut cmd = Command::new("cc");
            cmd.args(["-no-pie", "-Wl,--gc-sections"])
                .arg(&obj)
                .arg("-o")
                .arg(exe)
                .args(["-lc", "-lm"])
                .args(extra);
            let mut cmd = match stubs {
                Some(stubs) => with_first_input(&cmd, stubs),
                None => cmd,
            };
            assert!(cmd.status().unwrap().success());
        };
        let relocs = |exe: &std::path::Path, kind: &str| -> BTreeSet<String> {
            let out = Command::new("readelf").arg("-rW").arg(exe).output().unwrap();
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter(|l| l.contains(kind))
                .filter_map(|l| l.split_whitespace().nth(4).map(|s| s.to_string()))
                .collect()
        };
        let imports = |exe: &std::path::Path| -> BTreeSet<String> {
            let out = Command::new("readelf").arg("--dyn-syms").arg("-W").arg(exe).output().unwrap();
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter(|l| l.contains(" UND "))
                .filter_map(|l| l.split_whitespace().nth(7).map(|s| s.to_string()))
                .collect()
        };
        let base = dir.join("base");
        link(&base, &[], None);
        let eager = relocs(&base, "R_X86_64_GLOB_DAT");
        assert!(eager.iter().any(|r| r.starts_with("malloc@")), "{eager:?}");

        // what the input scan reports: strong references, minus `cbrt`
        // (defined) and `gettid` (weak); `calloc` is referenced by dead code
        let candidates: BTreeSet<String> = names(&["malloc", "strcpy", "strlen", "printf", "sqrt", "free", "calloc"])
            .into_iter()
            .collect();
        let wrapped = wrapped_functions(&candidates, ["-lc", "-lm"].map(OsStr::new).into_iter());
        assert_eq!(wrapped.len(), candidates.len(), "{wrapped:?}");
        let stubs = dir.join("lazy-imports.o");
        std::fs::write(&stubs, stub_object(&wrapped).unwrap()).unwrap();
        let lazy_exe = dir.join("lazy");
        link(&lazy_exe, &wrap_args(&wrapped), Some(&stubs));

        let run = |exe: &std::path::Path| Command::new(exe).output().unwrap();
        let (before, after) = (run(&base), run(&lazy_exe));
        assert!(after.status.success());
        assert_eq!(before.stdout, after.stdout);
        assert_eq!(after.stdout, b"1 2.000 2.0 1\n");
        assert_eq!(imports(&base), imports(&lazy_exe), "the same imports, the same versions");
        assert!(!imports(&lazy_exe).iter().any(|s| s.starts_with("calloc")));
        let eager = relocs(&lazy_exe, "R_X86_64_GLOB_DAT");
        let lazy = relocs(&lazy_exe, "R_X86_64_JUMP_SLOT");
        for name in ["malloc", "strcpy", "strlen", "printf", "sqrt", "free"] {
            assert!(!eager.iter().any(|r| r.starts_with(&format!("{name}@"))), "{name}: {eager:?}");
            assert!(lazy.iter().any(|r| r.starts_with(&format!("{name}@"))), "{name}: {lazy:?}");
        }
        // the weak reference keeps its GOT slot: its address may be null
        assert!(eager.iter().any(|r| r.starts_with("gettid@")), "{eager:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
