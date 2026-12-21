//! The digest that binds an effects table to the archive it was computed from.
//!
//! It covers every byte of the archive except the contents of debug sections,
//! which the analyzer never reads and which outweigh everything else in a
//! development build. perry recomputes it on every compile, so those bytes are
//! not read at all. What the parser does not recognise is hashed.

use object::read::archive::ArchiveFile;
use object::{BinaryFormat, File, Object, ObjectSection, ReadCache, SectionKind};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// The size of the archive at `path` and the SHA-256 of what it links: the
/// bytes outside [`debug_contents`], then the offset and length of each range
/// left out. Without debug sections it is the SHA-256 of the file.
pub(crate) fn archive_digest(path: &Path) -> std::io::Result<(u64, [u8; 32])> {
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    let skipped = debug_contents(&file, size);
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut at = 0;
    for (start, end) in skipped.iter().copied().chain([(size, size)]) {
        file.seek(SeekFrom::Start(at))?;
        let mut left = start - at;
        while left > 0 {
            let want = left.min(buffer.len() as u64) as usize;
            file.read_exact(&mut buffer[..want])?;
            hasher.update(&buffer[..want]);
            left -= want as u64;
        }
        at = end;
    }
    for (start, end) in skipped {
        hasher.update(start.to_le_bytes());
        hasher.update((end - start).to_le_bytes());
    }
    Ok((size, hasher.finalize().into()))
}

/// The `(start, end)` file ranges of the debug sections of every object in the
/// archive, ascending. Empty, so that everything is hashed, when the archive
/// does not parse or its ranges are not disjoint.
fn debug_contents(file: &std::fs::File, size: u64) -> Vec<(u64, u64)> {
    let cache = ReadCache::new(file);
    let Ok(archive) = ArchiveFile::parse(&cache) else {
        return Vec::new();
    };
    if archive.is_thin() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    for member in archive.members() {
        let Ok(member) = member else {
            return Vec::new();
        };
        let (base, len) = member.file_range();
        let Ok(object) = File::parse(cache.range(base, len)) else {
            continue;
        };
        for section in object.sections().filter(|s| is_debug(object.format(), s)) {
            if let Some((offset, len)) = section.file_range().filter(|r| r.1 > 0) {
                ranges.push((base + offset, base + offset + len));
            }
        }
    }
    ranges.sort_unstable();
    let disjoint = ranges.windows(2).all(|w| w[0].1 <= w[1].0);
    if !disjoint || ranges.last().is_some_and(|last| last.1 > size) {
        return Vec::new();
    }
    ranges
}

/// A section that is never loaded and holds debug information. ELF has no
/// section kind for it: the name says so, and a loaded section has another
/// kind. COFF does not set its debug sections apart, so they are hashed.
fn is_debug<'data, S: ObjectSection<'data>>(format: BinaryFormat, section: &S) -> bool {
    match section.kind() {
        SectionKind::Debug => true,
        SectionKind::Other | SectionKind::OtherString if format == BinaryFormat::Elf => {
            section.name().is_ok_and(|n| n.starts_with(".debug_"))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use object::write::{Object as Writer, StandardSegment};
    use object::{Architecture, Endianness, SectionFlags};

    const TEXT: &[u8] = b"code bytes";
    const DATA: &[u8] = b"data bytes";
    const DEBUG: &[u8] = b"debug information";

    /// An `ar` archive of one object with code, data and two debug sections,
    /// between two members that are not objects.
    fn archive(format: BinaryFormat) -> Vec<u8> {
        let mut object = Writer::new(format, Architecture::Aarch64, Endianness::Little);
        for (segment, name, kind, bytes) in [
            (StandardSegment::Text, "__text", SectionKind::Text, TEXT),
            (StandardSegment::Data, "__data", SectionKind::Data, DATA),
            (StandardSegment::Debug, "info", SectionKind::Debug, DEBUG),
            (
                StandardSegment::Debug,
                "str",
                SectionKind::DebugString,
                DEBUG,
            ),
        ] {
            let name = match (format, segment) {
                (BinaryFormat::Elf, StandardSegment::Debug) => format!(".debug_{name}"),
                (_, StandardSegment::Debug) => format!("__debug_{name}"),
                _ => name.to_owned(),
            };
            let segment = object.segment_name(segment).to_vec();
            let id = object.add_section(segment, name.into_bytes(), kind);
            object.append_section_data(id, bytes, 1);
        }
        ar(&[b"not an object", &object.write().unwrap(), b"tail"])
    }

    fn ar(members: &[&[u8]]) -> Vec<u8> {
        let mut out = b"!<arch>\n".to_vec();
        for (i, bytes) in members.iter().enumerate() {
            let name = format!("m{i}.o/");
            let head = format!(
                "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
                0,
                0,
                0,
                644,
                bytes.len()
            );
            out.extend_from_slice(head.as_bytes());
            out.extend_from_slice(bytes);
            if bytes.len() % 2 == 1 {
                out.push(b'\n');
            }
        }
        out
    }

    fn digest(bytes: &[u8]) -> (u64, [u8; 32]) {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), bytes).unwrap();
        archive_digest(file.path()).unwrap()
    }

    fn occurrences(bytes: &[u8], needle: &[u8]) -> Vec<usize> {
        (0..bytes.len())
            .filter(|&i| bytes[i..].starts_with(needle))
            .collect()
    }

    #[test]
    fn every_byte_outside_the_debug_contents_changes_the_digest() {
        for format in [BinaryFormat::Elf, BinaryFormat::MachO] {
            let bytes = archive(format);
            let debug = occurrences(&bytes, DEBUG);
            assert_eq!(debug.len(), 2, "{format:?}");
            let want = digest(&bytes);
            for at in 0..bytes.len() {
                let mut edited = bytes.clone();
                edited[at] ^= 1;
                let skipped = debug.iter().any(|&d| (d..d + DEBUG.len()).contains(&at));
                assert_eq!(digest(&edited) == want, skipped, "{format:?} byte {at}");
            }
        }
    }

    #[test]
    fn a_loaded_section_with_a_debug_name_is_hashed() {
        let mut object = Writer::new(BinaryFormat::Elf, Architecture::Aarch64, Endianness::Little);
        let id = object.add_section(Vec::new(), b".debug_table".to_vec(), SectionKind::Data);
        object.section_mut(id).flags = SectionFlags::Elf {
            sh_type: object::elf::SHT_PROGBITS,
            sh_flags: object::elf::SHF_ALLOC | object::elf::SHF_WRITE,
        };
        object.append_section_data(id, DATA, 1);
        let bytes = ar(&[&object.write().unwrap()]);
        let mut edited = bytes.clone();
        edited[occurrences(&bytes, DATA)[0]] ^= 1;
        assert_ne!(digest(&bytes), digest(&edited));
    }

    #[test]
    fn an_archive_that_does_not_parse_is_hashed_whole() {
        let mut bytes = archive(BinaryFormat::MachO);
        // A member header whose end marker is gone.
        bytes[8 + 58] = b'x';
        let whole: [u8; 32] = Sha256::digest(&bytes).into();
        assert_eq!(digest(&bytes), (bytes.len() as u64, whole));
    }
}
