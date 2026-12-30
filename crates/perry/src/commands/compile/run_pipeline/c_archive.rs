//! The archive of `--output-type cstaticlib`: one object file and the list
//! of its functions that a linker reads. Perry writes it itself, so that it
//! holds no date, no user and no path, and is the same on every system.

/// The name of the object file in the archive.
pub(super) const MEMBER: &str = "perry_native.o";

/// The header of a member: its name, then date, user, group, mode and size
/// as text. Everything but the name and the size is the same for all.
fn member_header(name: &str, size: usize) -> Vec<u8> {
    format!("{name:<16}{:<12}{:<6}{:<6}{:<8}{size:<10}`\n", 0, 0, 0, 644).into_bytes()
}

/// A number of four bytes, in the order `is_big_endian` says.
fn word(value: usize, is_big_endian: bool) -> [u8; 4] {
    match is_big_endian {
        true => (value as u32).to_be_bytes(),
        false => (value as u32).to_le_bytes(),
    }
}

/// An archive of `object` in the form ELF linkers read. `symbols` are the
/// names it defines for others.
fn elf_archive(object: &[u8], symbols: &[String]) -> Vec<u8> {
    let names: usize = symbols.iter().map(|name| name.len() + 1).sum();
    let table = 4 + 4 * symbols.len() + names;
    let table = table.next_multiple_of(2);
    let member = 8 + 60 + table;
    let mut out = b"!<arch>\n".to_vec();
    out.extend(member_header("/", table));
    out.extend(word(symbols.len(), true));
    for _ in symbols {
        out.extend(word(member, true));
    }
    for name in symbols {
        out.extend(name.as_bytes());
        out.push(0);
    }
    out.resize(member, 0);
    out.extend(member_header(&format!("{MEMBER}/"), object.len()));
    out.extend(object);
    if object.len() % 2 == 1 {
        out.push(b'\n');
    }
    out
}

/// A name as Apple's archives write it, after the header: filled up so
/// that what follows starts at a multiple of eight bytes.
fn apple_name(name: &str) -> Vec<u8> {
    let mut bytes = name.as_bytes().to_vec();
    bytes.resize(name.len().next_multiple_of(8) + 4, 0);
    bytes
}

/// An archive of `object` in the form Apple's linker reads.
fn apple_archive(object: &[u8], symbols: &[String]) -> Vec<u8> {
    let mut symbols: Vec<&String> = symbols.iter().collect();
    symbols.sort();
    let mut names = Vec::new();
    let mut places = Vec::new();
    for name in &symbols {
        places.push(names.len());
        names.extend(name.as_bytes());
        names.push(0);
    }
    names.resize(names.len().next_multiple_of(8), 0);
    let table_name = apple_name("__.SYMDEF SORTED");
    let table = 4 + 8 * symbols.len() + 4 + names.len();
    let member = 8 + 60 + table_name.len() + table;
    let mut out = b"!<arch>\n".to_vec();
    let header_name = format!("#1/{}", table_name.len());
    out.extend(member_header(&header_name, table_name.len() + table));
    out.extend(&table_name);
    out.extend(word(8 * symbols.len(), false));
    for place in places {
        out.extend(word(place, false));
        out.extend(word(member, false));
    }
    out.extend(word(names.len(), false));
    out.extend(names);
    let name = apple_name(MEMBER);
    let size = object.len().next_multiple_of(8);
    out.extend(member_header(
        &format!("#1/{}", name.len()),
        name.len() + size,
    ));
    out.extend(name);
    out.extend(object);
    out.resize(out.len() + size - object.len(), b'\n');
    out
}

/// The archive that holds `object`, which defines `symbols` for others.
pub(super) fn archive(object: &[u8], symbols: &[String], is_apple: bool) -> Vec<u8> {
    match is_apple {
        true => apple_archive(object, symbols),
        false => elf_archive(object, symbols),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use object::read::archive::{ArchiveFile, ArchiveKind};

    type ArchiveContents = (ArchiveKind, Vec<(String, Vec<u8>, u64)>, Vec<(String, u64)>);

    /// The members of an archive and the names in its list, each with the
    /// place of the member it is in.
    fn read(bytes: &[u8]) -> ArchiveContents {
        let file = ArchiveFile::parse(bytes).expect("an archive");
        let members = file.members().map(|member| {
            let member = member.expect("a member");
            let name = String::from_utf8_lossy(member.name()).into_owned();
            let data = member.data(bytes).expect("the data").to_vec();
            (name, data, member.file_range().0)
        });
        let symbols = file.symbols().expect("the list").into_iter().flatten();
        let symbols = symbols.map(|symbol| {
            let symbol = symbol.expect("a symbol");
            let name = String::from_utf8_lossy(symbol.name()).into_owned();
            (name, symbol.offset().0)
        });
        (file.kind(), members.collect(), symbols.collect())
    }

    #[test]
    fn an_elf_archive_has_one_object_and_its_names() {
        let names = ["twice".to_string(), "add".to_string()];
        for object in [&b"an object"[..], b"an object."] {
            let bytes = archive(object, &names, false);
            let (kind, members, symbols) = read(&bytes);
            assert_eq!(kind, ArchiveKind::Gnu);
            assert_eq!(members.len(), 1);
            let (name, data, start) = &members[0];
            assert_eq!((name.as_str(), data.as_slice()), (MEMBER, object));
            assert_eq!(bytes.len() % 2, 0);
            let header = start - 60;
            assert_eq!(
                symbols,
                [("twice".to_string(), header), ("add".to_string(), header)]
            );
        }
        // No date, user or group, as an archiver in its deterministic mode.
        let bytes = archive(b"an object", &names, false);
        let header = String::from_utf8_lossy(&bytes[8..68]).into_owned();
        assert_eq!(
            header,
            format!(
                "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
                "/", 0, 0, 0, 644, 22
            )
        );
    }

    #[test]
    fn an_apple_archive_has_one_object_and_its_names() {
        let names = ["_twice".to_string(), "_add".to_string()];
        for object in [&b"an object"[..], b"an object, eight"] {
            let bytes = archive(object, &names, true);
            let (kind, members, symbols) = read(&bytes);
            assert_eq!(kind, ArchiveKind::Bsd);
            assert_eq!(members.len(), 1);
            let (name, data, start) = &members[0];
            assert_eq!(name, MEMBER);
            // Apple's archiver fills an object up to eight bytes.
            assert!(data.starts_with(object));
            assert_eq!(data.len(), object.len().next_multiple_of(8));
            assert_eq!((start % 8, bytes.len() % 8), (0, 0));
            let header = start - 60 - 20;
            assert_eq!(
                symbols,
                [("_add".to_string(), header), ("_twice".to_string(), header)]
            );
        }
    }
}
