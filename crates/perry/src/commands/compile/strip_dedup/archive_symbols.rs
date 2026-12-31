//! The symbols of an archive's members and of its index.
//!
//! Read in process: `nm` prints every symbol of a runtime or stdlib archive to
//! answer a question about a few. An archive with a member the native reader
//! does not parse (LLVM bitcode) goes to `nm` whole.

use super::nm_command::nm_command;
use object::{Object, ObjectSymbol, ReadRef};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Symbol names by the name of the member that holds them. A member without
/// any has no entry; members that share a name share one.
pub(super) type MemberSymbols = HashMap<String, HashSet<String>>;

/// An archive's member names, for the question "which of them contain this
/// name". Asked for each of a wrapper's members against the stdlib's, it is
/// one scan of the joined names instead of a search set up per pair.
pub(super) struct MemberNames(String);

impl MemberNames {
    pub(super) fn new(names: &[String]) -> Self {
        MemberNames(names.join("\n"))
    }

    pub(super) fn containing<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        let mut end = 0;
        memchr::memmem::find_iter(self.0.as_bytes(), name.as_bytes()).filter_map(move |at| {
            // A second match inside the line just yielded.
            if at < end {
                return None;
            }
            let start = self.0[..at].rfind('\n').map_or(0, |i| i + 1);
            end = self.0[at..].find('\n').map_or(self.0.len(), |i| at + i);
            Some(&self.0[start..end])
        })
    }
}

type Cache = object::ReadCache<std::fs::File>;
type Symbol<'d, 'f> = object::Symbol<'d, 'f, object::ReadCacheRange<'d, std::fs::File>>;

/// `nm --defined-only`: a common symbol is a definition.
fn defines(symbol: &Symbol) -> bool {
    !symbol.is_undefined() || symbol.is_common()
}

/// How a COFF short import member starts. A big object shares the first two
/// words; the version that follows tells them apart.
const SHORT_IMPORT: &[u8] = &[0, 0, 0xff, 0xff, 0, 0];

/// The symbols a COFF short import member defines, as `nm` lists them: the
/// import table slot, and the thunk of a function.
fn import_symbols(member: &[u8]) -> Option<Vec<String>> {
    if !member.starts_with(SHORT_IMPORT) {
        return None;
    }
    let import = object::read::coff::ImportFile::parse(member).ok()?;
    let symbol = String::from_utf8_lossy(import.symbol()).into_owned();
    let mut names = vec![format!("__imp_{symbol}")];
    if matches!(import.import_type(), object::read::coff::ImportType::Code) {
        names.push(symbol);
    }
    Some(names)
}

/// The named symbols `keep` accepts, by member; an import member's are all
/// definitions, taken with `keep_imports`. `None` when a member is no native
/// object.
fn member_symbols(
    archive: &Path,
    keep_imports: bool,
    keep: impl Fn(&Symbol) -> bool,
) -> Option<MemberSymbols> {
    let data = Cache::new(std::fs::File::open(archive).ok()?);
    let members = object::read::archive::ArchiveFile::parse(&data).ok()?;
    let mut by_member = MemberSymbols::new();
    for member in members.members() {
        let member = member.ok()?;
        let (offset, size) = member.file_range();
        // The cache keeps what it reads: only an import is read whole.
        let start = size.min(SHORT_IMPORT.len() as u64);
        let is_import = (&data).read_bytes_at(offset, start).ok()? == SHORT_IMPORT;
        if is_import && let Some(names) = import_symbols(member.data(&data).ok()?) {
            if keep_imports {
                let name = String::from_utf8_lossy(member.name()).into_owned();
                by_member.entry(name).or_default().extend(names);
            }
            continue;
        }
        let object = object::File::parse(data.range(offset, size)).ok()?;
        let names: Vec<String> = object
            .symbols()
            .filter(|s| {
                !matches!(
                    s.kind(),
                    object::SymbolKind::File | object::SymbolKind::Section
                )
            })
            .filter(&keep)
            .filter_map(|s| s.name().ok().filter(|n| !n.is_empty()).map(str::to_string))
            .collect();
        if !names.is_empty() {
            let name = String::from_utf8_lossy(member.name()).into_owned();
            by_member.entry(name).or_default().extend(names);
        }
    }
    Some(by_member)
}

/// The names `keep` accepts in the archive's symbol index, by the member each
/// entry names. `None` without a readable, non-empty index.
fn indexed_symbols(archive: &Path, keep: impl Fn(&str) -> bool) -> Option<MemberSymbols> {
    let data = Cache::new(std::fs::File::open(archive).ok()?);
    let archive = object::read::archive::ArchiveFile::parse(&data).ok()?;
    let mut by_offset: HashMap<u64, HashSet<String>> = HashMap::new();
    let mut indexed = false;
    for symbol in archive.symbols().ok()?? {
        let symbol = symbol.ok()?;
        indexed = true;
        let name = String::from_utf8_lossy(symbol.name());
        if keep(&name) {
            let names = by_offset.entry(symbol.offset().0).or_default();
            names.insert(name.into_owned());
        }
    }
    let mut by_member = MemberSymbols::new();
    for (offset, names) in by_offset {
        let member = archive.member(object::read::archive::ArchiveOffset(offset));
        let name = String::from_utf8_lossy(member.ok()?.name()).into_owned();
        by_member.entry(name).or_default().extend(names);
    }
    indexed.then_some(by_member)
}

/// Whether the archive's symbol index lists `name`, with or without Mach-O's
/// leading underscore. `None` without a readable, non-empty index.
pub(in crate::commands::compile) fn index_defines(archive: &Path, name: &str) -> Option<bool> {
    let is_name = |symbol: &str| symbol == name || symbol.strip_prefix('_') == Some(name);
    indexed_symbols(archive, is_name).map(|found| !found.is_empty())
}

/// Every symbol each member defines, local ones included. `None` when neither
/// reader can read the archive, so callers can fall back to the legacy
/// name-pattern path.
pub(super) fn collect_archive_symbols_by_member(
    llvm_nm: &Path,
    archive: &Path,
) -> Option<MemberSymbols> {
    if let Some(symbols) = member_symbols(archive, true, defines) {
        return Some(symbols);
    }
    let out = nm_command(llvm_nm)
        .arg("--defined-only")
        .arg("--format=bsd")
        .arg(archive)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let parsed = parse_nm_archive_output(&String::from_utf8_lossy(&out.stdout));
    if !parsed.is_empty() {
        return Some(parsed);
    }

    let out = nm_command(llvm_nm)
        .arg("--defined-only")
        .arg("--format=just-symbols")
        .arg(archive)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse_nm_archive_output(&String::from_utf8_lossy(
        &out.stdout,
    )))
}

/// Per-member map of *externally-defined* symbols only — the per-member
/// analogue of [`collect_archive_global_symbols_flat`]. Used to compute a
/// member's surviving-export keep-list for `--keep-global-symbols` (#8455).
pub(super) fn collect_archive_global_symbols_by_member(
    llvm_nm: &Path,
    archive: &Path,
) -> Option<MemberSymbols> {
    if let Some(symbols) = member_symbols(archive, true, |s| defines(s) && s.is_global()) {
        return Some(symbols);
    }
    let out = nm_command(llvm_nm)
        .arg("--defined-only")
        .arg("--extern-only")
        .arg("--format=bsd")
        .arg(archive)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse_nm_archive_output(&String::from_utf8_lossy(
        &out.stdout,
    )))
}

/// Per-member symbols the archive index says the linker can actually load.
/// Falls back to the members' extern-defined symbols only when the archive has
/// no index at all, matching [`collect_archive_global_symbols_flat`]'s legacy
/// behavior for index-less COFF/ELF archives.
pub(super) fn collect_archive_provided_symbols_by_member(
    llvm_nm: &Path,
    archive: &Path,
) -> Option<MemberSymbols> {
    if let Some(symbols) = indexed_symbols(archive, |_| true) {
        return Some(symbols);
    }
    let out = nm_command(llvm_nm)
        .arg("--print-armap")
        .arg(archive)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let indexed = parse_nm_archive_map(&String::from_utf8_lossy(&out.stdout));
    if !indexed.is_empty() {
        return Some(indexed);
    }
    collect_archive_global_symbols_by_member(llvm_nm, archive)
}

/// [`collect_archive_provided_symbols_by_member`] for the names `keep` accepts.
pub(super) fn collect_archive_provided_symbols_named(
    llvm_nm: &Path,
    archive: &Path,
    keep: impl Fn(&str) -> bool,
) -> Option<MemberSymbols> {
    if let Some(symbols) = indexed_symbols(archive, &keep) {
        return Some(symbols);
    }
    let mut symbols = collect_archive_provided_symbols_by_member(llvm_nm, archive)?;
    symbols.retain(|_, names| {
        names.retain(|name| keep(name));
        !names.is_empty()
    });
    Some(symbols)
}

/// Flat union of every symbol defined anywhere in the archive.
#[cfg(test)]
pub(super) fn collect_archive_symbols_flat(llvm_nm: &Path, archive: &Path) -> HashSet<String> {
    collect_archive_symbols_by_member(llvm_nm, archive)
        .map(|by_member| by_member.into_values().flatten().collect())
        .unwrap_or_default()
}

/// Flat union of every symbol the archive can actually PROVIDE to the linker.
/// Distinct from [`collect_archive_symbols_flat`], which includes local
/// definitions: a local definition cannot satisfy a cross-object reference,
/// so callers deciding "can this reference resolve from that archive
/// instead?" must use this variant.
///
/// #8455: read from the archive's symbol INDEX (armap), not the members'
/// symbol tables — the linker selects archive members exclusively via the
/// index, so the index is the ground truth for resolvability. The two are
/// known to diverge: a thin-LTO build internalizes std CGU symbols (local in
/// the nlist, absent from the index), and an `llvm-objcopy`-rewritten member
/// can keep `N_EXT` symbols in its nlist that the index no longer carries.
/// Counting either as "provided" drops/localizes the only loadable copy and
/// the final link fails with `symbol(s) not found` for a symbol `nm` still
/// shows as `T`. Falls back to nm's extern-defined view only when the archive
/// has no index at all.
pub(super) fn collect_archive_global_symbols_flat(
    llvm_nm: &Path,
    archive: &Path,
) -> HashSet<String> {
    collect_archive_provided_symbols_by_member(llvm_nm, archive)
        .unwrap_or_default()
        .into_values()
        .flatten()
        .collect()
}

/// The symbols each member *references* but does not define. `None` as for
/// [`collect_archive_symbols_by_member`].
pub(super) fn collect_archive_undefined_by_member(
    llvm_nm: &Path,
    archive: &Path,
) -> Option<MemberSymbols> {
    if let Some(symbols) = member_symbols(archive, false, |s| s.is_global() && !defines(s)) {
        return Some(symbols);
    }
    let out = nm_command(llvm_nm)
        .arg("--undefined-only")
        .arg("--format=bsd")
        .arg(archive)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse_nm_archive_output(&String::from_utf8_lossy(
        &out.stdout,
    )))
}

/// Parse `nm --defined-only` archive output into a per-member symbol map.
///
/// LLVM `--format=just-symbols` output shape:
/// ```text
/// member1.o:
/// SYM_A
/// SYM_B
///
/// member2.o:
/// SYM_C
/// ```
/// Lines ending in `:` start a member; subsequent non-empty lines are
/// symbol names. GNU `nm --format=bsd` uses the same member headers but
/// includes address/type fields before each symbol. Some nm versions wrap
/// the header as `archive.a(member.o):` — we strip the parens so the map is
/// keyed off the bare member name, matching `ar t` output.
pub(super) fn parse_nm_archive_output(nm_stdout: &str) -> MemberSymbols {
    let mut map: MemberSymbols = MemberSymbols::new();
    let mut current: Option<String> = None;
    for line in nm_stdout.lines() {
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(raw) = trimmed.strip_suffix(':') {
            let member = if let (Some(open), Some(close)) = (raw.rfind('('), raw.rfind(')')) {
                if open < close {
                    raw[open + 1..close].to_string()
                } else {
                    raw.to_string()
                }
            } else {
                raw.to_string()
            };
            current = Some(member);
        } else if let Some(ref m) = current {
            map.entry(m.clone())
                .or_default()
                .insert(parse_nm_symbol_line(trimmed).to_string());
        }
    }
    map
}

fn parse_nm_symbol_line(line: &str) -> &str {
    let mut parts = line.split_whitespace();
    let first = parts.next().unwrap_or(line);
    let second = parts.next();
    if let Some(value) = second
        && is_nm_symbol_type(value)
    {
        return parts.next().unwrap_or(line);
    }
    if is_nm_symbol_type(first) {
        return second.unwrap_or(line);
    }
    line
}

fn is_nm_symbol_type(value: &str) -> bool {
    value.len() == 1 && value.as_bytes()[0].is_ascii_alphabetic()
}

pub(super) fn parse_nm_archive_map(stdout: &str) -> MemberSymbols {
    let mut in_map = false;
    let mut by_member: MemberSymbols = MemberSymbols::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed == "Archive map" {
            in_map = true;
            continue;
        }
        if !in_map {
            continue;
        }
        if trimmed.is_empty() {
            break;
        }
        // Symbol names never contain spaces; the member path after the FIRST
        // " in " may (so split from the left).
        if let Some((symbol, member)) = trimmed.split_once(" in ") {
            by_member
                .entry(member.to_string())
                .or_default()
                .insert(symbol.to_string());
        }
    }
    by_member
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_names_yields_each_containing_name_once() {
        let names = ["aab-aab.o", "b.o", "xaab.o", "c.o"].map(str::to_string);
        let names = MemberNames::new(&names);
        let found = |name| names.containing(name).collect::<Vec<_>>();
        assert_eq!(found("aab"), ["aab-aab.o", "xaab.o"]);
        assert_eq!(found("b.o"), ["aab-aab.o", "b.o", "xaab.o"]);
        assert_eq!(found("c.o"), ["c.o"]);
        assert!(found("d.o").is_empty());
    }

    /// A descriptor name holds spaces and can end in `:`, as a member header
    /// does in what `nm` prints, so the archive has to be read without it.
    #[cfg(unix)]
    #[test]
    fn symbols_are_read_without_nm() {
        let prefix = if cfg!(target_vendor = "apple") {
            "_"
        } else {
            ""
        };
        let temp = tempfile::tempdir().unwrap();
        let run = |tool: &str, args: &[&str]| {
            let mut command = std::process::Command::new(tool);
            let status = command.current_dir(temp.path()).args(args).status();
            assert!(status.unwrap().success(), "{tool} {args:?}");
        };
        let source = r#"
            extern int wanted(void);
            static __attribute__((used)) int hidden(void) { return 1; }
            int provided(void) { return wanted() + hidden(); }
            __asm__(".data\n.globl \"info a::1::\"\n\"info a::1::\":\n.long 0\n");
        "#;
        std::fs::write(temp.path().join("m.c"), source).unwrap();
        run("cc", &["-c", "m.c", "-o", "m.o"]);
        run("ar", &["rcs", "lib.a", "m.o"]);

        let archive = temp.path().join("lib.a");
        let no_nm = Path::new("/nonexistent/nm");
        let named = |symbols: Option<MemberSymbols>| {
            let mut symbols: Vec<_> = symbols.expect("read in process")["m.o"]
                .iter()
                .filter(|name| !name.starts_with("ltmp"))
                .map(|name| name.strip_prefix(prefix).unwrap_or(name).to_string())
                .collect();
            symbols.sort();
            symbols
        };
        let exported = ["info a::1::", "provided"];
        assert_eq!(
            named(collect_archive_symbols_by_member(no_nm, &archive)),
            ["hidden", "info a::1::", "provided"]
        );
        assert_eq!(
            named(collect_archive_global_symbols_by_member(no_nm, &archive)),
            exported
        );
        assert_eq!(
            named(collect_archive_provided_symbols_by_member(no_nm, &archive)),
            exported
        );
        assert_eq!(
            named(collect_archive_provided_symbols_named(
                no_nm,
                &archive,
                |name| { name.ends_with("provided") }
            )),
            ["provided"]
        );
        assert_eq!(
            named(collect_archive_undefined_by_member(no_nm, &archive)),
            ["wanted"]
        );
    }

    #[test]
    fn a_short_import_member_defines_its_slot_and_a_function_its_thunk() {
        let import = |kind: u16| {
            // IMPORT_OBJECT_HEADER, then the symbol and the DLL. Name type 1:
            // the import is named as the symbol.
            let mut member = vec![0, 0, 0xff, 0xff, 0, 0, 0x64, 0x86, 0, 0, 0, 0];
            let names = b"GetTickCount\0KERNEL32.dll\0";
            member.extend((names.len() as u32).to_le_bytes());
            member.extend(0u16.to_le_bytes());
            member.extend((kind | 1 << 2).to_le_bytes());
            member.extend(names);
            member
        };
        let (code, data) = (0, 1);
        assert_eq!(
            import_symbols(&import(code)).unwrap(),
            ["__imp_GetTickCount", "GetTickCount"]
        );
        assert_eq!(
            import_symbols(&import(data)).unwrap(),
            ["__imp_GetTickCount"]
        );
        let mut big_object = import(code);
        big_object[4] = 2;
        assert_eq!(import_symbols(&big_object), None);
    }
}
