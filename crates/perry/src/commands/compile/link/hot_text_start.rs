//! The start tier of the default hot-text order: the runtime functions this
//! program's own start code reaches, placed ahead of the corpus tiers.
//!
//! `hot_text_order.txt` holds what a corpus of ordinary programs runs. What a
//! program runs at start beyond that follows from its own code: its start run
//! (`main` and the functions codegen gathered into `.text.startup.*` and
//! `perry_js_text.start.*`, `inprocess::function_layout`) calls the runtime
//! entry points of the modules and features it uses. The link reads that call
//! graph from the inputs it links anyway: the program objects and the runtime
//! archives, direct calls only (the branch relocations), [`START_DEPTH`] calls
//! from the start run. The runtime functions found are placed first in the
//! hot run, in the order they were reached; the listed tiers follow, a
//! function placed here keeps no second place.
//!
//! Nothing is recorded, kept or looked up per program: the graph is the
//! program's compile-time shape, read once per link. The script that carries
//! the tier is the cached default script with the tier's rules in front,
//! written next to the link's other per-process inputs and removed after the
//! link (like the lazy-import stubs), so the object and link caches see the
//! same inputs as before. A link that cannot read an input keeps the default
//! script: the order is layout only.

use object::read::archive::ArchiveFile;
use object::{
    Object, ObjectSection, ObjectSymbol, ReadCache, RelocationFlags, RelocationTarget,
    SectionIndex, SymbolIndex,
};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Calls followed from the start run. One more level than codegen's start
/// run (which already holds the start roots' direct callees): the runtime
/// entry points the start code calls and what they call in turn. Deeper
/// levels grow fast (about 0.2 MB at two levels from the start run of a
/// 140-module program, 0.7 MB at three) and run ever more rarely at start,
/// and each byte placed here pushes the corpus tiers back.
const START_DEPTH: u32 = 2;

/// The line of the default script the start tier goes behind.
const HOT_RUN_START: &str = "__perry_rt_hot_text_start = .;\n";

/// Whether a relocation is a direct call or tail call.
fn is_branch(flags: RelocationFlags) -> bool {
    match flags {
        RelocationFlags::Elf { r_type } => matches!(
            r_type,
            object::elf::R_X86_64_PLT32
                | object::elf::R_AARCH64_CALL26
                | object::elf::R_AARCH64_JUMP26
        ),
        _ => false,
    }
}

/// An object the graph walks: a program object or an archive member, its
/// defined global symbols by name (a call into another object names a global;
/// a call inside one names the symbol by index).
struct Unit<'a> {
    file: object::File<'a>,
    defined: HashMap<&'a str, SymbolIndex>,
    from_archive: bool,
}

impl<'a> Unit<'a> {
    fn new(file: object::File<'a>, from_archive: bool) -> Self {
        let defined = file
            .symbols()
            .filter(|s| s.is_global() && !s.is_undefined() && s.section_index().is_some())
            .filter_map(|s| Some((s.name().ok()?, s.index())))
            .collect();
        Unit {
            file,
            defined,
            from_archive,
        }
    }
}

/// The runtime archives this link pulls from: each one's symbol index.
struct Archive<'a> {
    file: ArchiveFile<'a, &'a ReadCache<File>>,
    data: &'a ReadCache<File>,
    index: HashMap<&'a [u8], u64>,
}

/// The runtime text sections the start run of `objects` reaches, in the order
/// reached. `None` when an input cannot be read.
pub(super) fn start_sections(objects: &[PathBuf], archives: &[&Path]) -> Option<Vec<String>> {
    let object_bytes: Vec<Vec<u8>> = objects
        .iter()
        .map(std::fs::read)
        .collect::<Result<_, _>>()
        .ok()?;
    let caches: Vec<ReadCache<File>> = archives
        .iter()
        .map(|p| File::open(p).map(ReadCache::new))
        .collect::<Result<_, _>>()
        .ok()?;
    let mut archive_files = Vec::new();
    for data in &caches {
        let file = ArchiveFile::parse(data).ok()?;
        let mut index = HashMap::new();
        for symbol in file.symbols().ok()?.into_iter().flatten() {
            let symbol = symbol.ok()?;
            index.entry(symbol.name()).or_insert(symbol.offset().0);
        }
        archive_files.push(Archive { file, data, index });
    }

    let mut units: Vec<Unit<'_>> = Vec::new();
    for bytes in &object_bytes {
        units.push(Unit::new(
            object::File::parse(bytes.as_slice()).ok()?,
            false,
        ));
    }
    // The program's own global text symbols, which a call resolves first.
    let mut program: HashMap<&str, (usize, SectionIndex)> = HashMap::new();
    for (u, unit) in units.iter().enumerate() {
        for symbol in unit.file.symbols() {
            if symbol.is_global()
                && !symbol.is_undefined()
                && let (Ok(name), Some(section)) = (symbol.name(), symbol.section_index())
            {
                program.entry(name).or_insert((u, section));
            }
        }
    }
    let mut members: HashMap<(usize, u64), usize> = HashMap::new();

    // The start run: `main` and the start sections codegen named.
    let mut queue: Vec<(usize, SectionIndex)> = Vec::new();
    for (u, unit) in units.iter().enumerate() {
        for section in unit.file.sections() {
            let Ok(name) = section.name() else { continue };
            if name.starts_with(perry_codegen::function_order::STARTUP_SECTION_PREFIX)
                || name.starts_with(perry_codegen::function_order::JS_START_SECTION_PREFIX)
            {
                queue.push((u, section.index()));
            }
        }
    }
    if let Some(&main) = program.get("main") {
        queue.push(main);
    }
    let mut seen: HashSet<(usize, SectionIndex)> = queue.iter().copied().collect();
    let mut reached: Vec<(usize, SectionIndex)> = Vec::new();

    for _ in 0..START_DEPTH {
        let mut next = Vec::new();
        for (u, s) in std::mem::take(&mut queue) {
            let Ok(section) = units[u].file.section_by_index(s) else {
                continue;
            };
            let mut targets = Vec::new();
            for (_, reloc) in section.relocations() {
                if !is_branch(reloc.flags()) {
                    continue;
                }
                let RelocationTarget::Symbol(index) = reloc.target() else {
                    continue;
                };
                let Ok(symbol) = units[u].file.symbol_by_index(index) else {
                    continue;
                };
                if let Some(section) = symbol.section_index() {
                    targets.push(Target::At(u, section));
                } else if let Ok(name) = symbol.name() {
                    targets.push(Target::Named(name));
                }
            }
            for target in targets {
                let node = match target {
                    Target::At(u, s) => Some((u, s)),
                    Target::Named(name) => match program.get(name) {
                        Some(&node) => Some(node),
                        None => resolve(name, &archive_files, &mut units, &mut members),
                    },
                };
                let Some(node) = node else { continue };
                if seen.insert(node) {
                    next.push(node);
                    reached.push(node);
                }
            }
        }
        queue = next;
    }

    let mut out = Vec::new();
    let mut names = HashSet::new();
    for (u, s) in reached {
        let unit = &units[u];
        if !unit.from_archive {
            continue;
        }
        let Ok(section) = unit.file.section_by_index(s) else {
            continue;
        };
        let Ok(name) = section.name() else { continue };
        if super::hot_text_order::literal_section(name) && names.insert(name) {
            out.push(name.to_string());
        }
    }
    Some(out)
}

enum Target<'a> {
    At(usize, SectionIndex),
    Named(&'a str),
}

/// The section defining `name` in the first archive whose index names it,
/// parsing that member on first use.
fn resolve<'a>(
    name: &str,
    archives: &[Archive<'a>],
    units: &mut Vec<Unit<'a>>,
    members: &mut HashMap<(usize, u64), usize>,
) -> Option<(usize, SectionIndex)> {
    let (a, offset) = archives
        .iter()
        .enumerate()
        .find_map(|(a, archive)| Some((a, *archive.index.get(name.as_bytes())?)))?;
    let u = match members.get(&(a, offset)) {
        Some(&u) => u,
        None => {
            let archive = &archives[a];
            let member = archive
                .file
                .member(object::read::archive::ArchiveOffset(offset))
                .ok()?;
            let bytes = member.data(archive.data).ok()?;
            let unit = Unit::new(object::File::parse(bytes).ok()?, true);
            units.push(unit);
            members.insert((a, offset), units.len() - 1);
            units.len() - 1
        }
    };
    let index = *units[u].defined.get(name)?;
    let section = units[u].file.symbol_by_index(index).ok()?.section_index()?;
    Some((u, section))
}

/// The default script with the start tier's rules at the front of the hot
/// run; `None` when the script has no hot run or the tier is empty.
fn with_start_tier(script: &str, sections: &[String]) -> Option<String> {
    let at = script.find(HOT_RUN_START)? + HOT_RUN_START.len();
    if sections.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(script.len() + sections.len() * 48);
    out.push_str(&script[..at]);
    out.push_str(&format!(
        "  /* start tier: {} sections */\n",
        sections.len()
    ));
    for section in sections {
        out.push_str("  *(");
        out.push_str(section);
        out.push_str(")\n");
    }
    out.push_str(&script[at..]);
    Some(out)
}

/// When `cmd` passes the default hot-text script (`hot_text_order::link_script`),
/// the same link with this program's start tier in front: the new command
/// and the per-process script to remove after the link. `None` keeps `cmd`.
pub(super) fn apply(
    cmd: &Command,
    objects: &[PathBuf],
    archives: &[&Path],
    cache: &Path,
    verbose: u8,
) -> Option<(Command, PathBuf)> {
    let args: Vec<_> = cmd.get_args().collect();
    let (at, script) = args.iter().enumerate().find_map(|(i, arg)| {
        let path = Path::new(arg.to_str()?.strip_prefix("-Wl,-T,")?);
        let file = path.file_name()?.to_str()?;
        (file.starts_with("hot-text-") && file.ends_with(".ld")).then(|| (i, path.to_path_buf()))
    })?;
    let text = std::fs::read_to_string(&script).ok()?;
    let sections = start_sections(objects, archives)?;
    let text = with_start_tier(&text, &sections)?;
    // per process: two compiles of one project share its cache dir
    let path = cache.join(format!("hot-text-start-{}.ld", std::process::id()));
    std::fs::write(&path, text).ok()?;
    if verbose > 0 {
        eprintln!(
            "[hot-text] start tier: {} runtime sections ahead of the listed tiers",
            sections.len()
        );
    }
    let mut new_cmd = Command::new(cmd.get_program());
    for (i, arg) in args.iter().enumerate() {
        if i == at {
            new_cmd.arg(format!("-Wl,-T,{}", path.display()));
        } else {
            new_cmd.arg(arg);
        }
    }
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
    Some((new_cmd, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_tier_goes_first_in_the_hot_run() {
        let script = "SECTIONS {\n .text : {\n  __perry_rt_hot_text_start = .;\n  *(.text.a)\n  __perry_rt_hot_text_end = .;\n }\n}\n";
        let out = with_start_tier(script, &[".text.b".into(), ".text.c".into()]).unwrap();
        let b = out.find("*(.text.b)").unwrap();
        let c = out.find("*(.text.c)").unwrap();
        let a = out.find("*(.text.a)").unwrap();
        assert!(out.find(HOT_RUN_START).unwrap() < b && b < c && c < a);
        assert!(with_start_tier(script, &[]).is_none());
        assert!(with_start_tier("SECTIONS {}\n", &[".text.b".into()]).is_none());
    }

    #[test]
    fn only_direct_calls_are_followed() {
        assert!(is_branch(RelocationFlags::Elf {
            r_type: object::elf::R_X86_64_PLT32
        }));
        assert!(is_branch(RelocationFlags::Elf {
            r_type: object::elf::R_AARCH64_CALL26
        }));
        assert!(!is_branch(RelocationFlags::Elf {
            r_type: object::elf::R_X86_64_PC32
        }));
        assert!(!is_branch(RelocationFlags::Elf {
            r_type: object::elf::R_X86_64_GOTPCREL
        }));
    }
}
