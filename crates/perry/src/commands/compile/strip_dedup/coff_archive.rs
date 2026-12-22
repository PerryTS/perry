//! COFF archives on a Windows machine without LLVM's binutils: `object` lists
//! and extracts the members, MSVC's `lib.exe` writes the new archive. Every
//! install that links with `link.exe` has `lib.exe` beside it.

use anyhow::{anyhow, bail, Context, Result};
use object::read::archive::ArchiveFile;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;

fn open(archive: &Path) -> Result<object::ReadCache<std::fs::File>> {
    let file =
        std::fs::File::open(archive).with_context(|| format!("open {}", archive.display()))?;
    Ok(object::ReadCache::new(file))
}

/// Member names in archive order, as `llvm-ar t` prints them.
pub(super) fn member_names(archive: &Path) -> Result<Vec<String>> {
    let data = open(archive)?;
    ArchiveFile::parse(&data)?
        .members()
        .map(|member| Ok(String::from_utf8_lossy(member?.name()).into_owned()))
        .collect()
}

/// Write `members` to `<out_dir>/<prefix>_<index>.obj`. A name listed twice
/// takes the first member of that name, then the second.
pub(super) fn extract(
    archive: &Path,
    members: &[&str],
    out_dir: &Path,
    prefix: &str,
) -> Result<Vec<PathBuf>> {
    let data = open(archive)?;
    let parsed = ArchiveFile::parse(&data)?;
    let mut by_name: HashMap<Vec<u8>, VecDeque<_>> = HashMap::new();
    for member in parsed.members() {
        let member = member?;
        by_name
            .entry(member.name().to_vec())
            .or_default()
            .push_back(member);
    }
    let mut written = Vec::with_capacity(members.len());
    for (index, name) in members.iter().enumerate() {
        let member = by_name
            .get_mut(name.as_bytes())
            .and_then(VecDeque::pop_front)
            .ok_or_else(|| anyhow!("{} has no member {name}", archive.display()))?;
        let object = out_dir.join(format!("{prefix}_{index}.obj"));
        std::fs::write(&object, member.data(&data)?)
            .with_context(|| format!("write {}", object.display()))?;
        written.push(object);
    }
    Ok(written)
}

/// Archive `objects`, all in `dir`, with MSVC's librarian. It reads them from
/// a response file, whose bare names need no quoting and no code page.
pub(super) fn write_with_lib_exe(
    lib_exe: &Path,
    output: &Path,
    dir: &Path,
    objects: &[PathBuf],
) -> Result<()> {
    let names: Vec<_> = objects
        .iter()
        .filter_map(|object| object.file_name()?.to_str())
        .collect();
    std::fs::write(dir.join("objects.rsp"), names.join("\r\n"))?;
    let result = Command::new(lib_exe)
        .arg("/NOLOGO")
        .arg(format!("/OUT:{}", output.display()))
        .arg("@objects.rsp")
        .current_dir(dir)
        .output()
        .with_context(|| format!("run {}", lib_exe.display()))?;
    if !result.status.success() {
        bail!(
            "{} failed: {}",
            lib_exe.display(),
            String::from_utf8_lossy(&result.stdout)
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(members: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = b"!<arch>\n".to_vec();
        for (name, bytes) in members {
            let name = format!("{name}/");
            let size = bytes.len();
            out.extend(format!("{name:<16}{:<32}{size:<10}`\n", 0).bytes());
            out.extend_from_slice(bytes);
            out.resize(out.len().next_multiple_of(2), b'\n');
        }
        out
    }

    #[test]
    fn members_that_share_a_name_are_each_extracted() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("ui.lib");
        std::fs::write(
            &lib,
            archive(&[("a.o", b"one"), ("b.o", b"skipped"), ("a.o", b"second")]),
        )
        .unwrap();
        assert_eq!(member_names(&lib).unwrap(), ["a.o", "b.o", "a.o"]);

        let objects = extract(&lib, &["a.o", "a.o"], dir.path(), "static").unwrap();
        let contents: Vec<_> = objects.iter().map(|o| std::fs::read(o).unwrap()).collect();
        assert_eq!(contents, [b"one".to_vec(), b"second".to_vec()]);
        assert!(extract(&lib, &["missing.o"], dir.path(), "static").is_err());
    }
}
