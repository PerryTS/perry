//! Concurrency-safe writes under the cache dir (`node_modules/.cache/perry`).
//!
//! Two compiles started at once in one cwd share that directory. A write is
//! therefore a temp file in the same directory renamed into place (a reader
//! sees the old or the new file, never a partial one), and directory creation
//! accepts a directory another compile made first.

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

/// `create_dir_all` that accepts a directory created by a concurrent compile.
pub(crate) fn create_dir_all(dir: &Path) -> io::Result<()> {
    let mut last = None;
    for _ in 0..8 {
        match std::fs::create_dir_all(dir) {
            Ok(()) => return Ok(()),
            Err(_) if dir.is_dir() => return Ok(()),
            Err(e) => {
                last = Some(e);
                std::thread::yield_now();
            }
        }
    }
    Err(last.unwrap())
}

/// Write `bytes` to `path` through a unique temp name and a rename. The
/// parent directory is created first.
pub(crate) fn write_atomic(path: &Path, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(parent) = parent {
        create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp_name = format!(
        ".{name}.tmp.{}.{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let tmp = match parent {
        Some(p) => p.join(tmp_name),
        None => tmp_name.into(),
    };
    let result = std::fs::write(&tmp, bytes).and_then(|_| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Like [`write_atomic`], but leaves a file that already holds `bytes`
/// untouched (an unchanged file keeps its mtime and the caches keyed by it).
pub(crate) fn write_if_changed(path: &Path, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    let bytes = bytes.as_ref();
    if std::fs::read(path).ok().as_deref() == Some(bytes) {
        return Ok(());
    }
    write_atomic(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_writers_on_one_path_all_succeed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a/b/synthetic-modules/native-esm-00.ts");
        let body = "export default 1;\n".repeat(2000);
        let handles: Vec<_> = (0..16)
            .map(|i| {
                let (path, body) = (path.clone(), body.clone());
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        if i % 2 == 0 {
                            write_if_changed(&path, &body)?;
                        } else {
                            write_atomic(&path, &body)?;
                        }
                        if let Ok(s) = std::fs::read_to_string(&path) {
                            assert_eq!(s, body, "reader saw a partial file");
                        }
                    }
                    io::Result::Ok(())
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap().unwrap();
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), body);
        let leftovers = std::fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(leftovers, 1, "temp files must not be left behind");
    }

    #[test]
    fn create_dir_all_accepts_existing_and_concurrent() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("x/y/z");
        let hs: Vec<_> = (0..8)
            .map(|_| {
                let t = target.clone();
                std::thread::spawn(move || create_dir_all(&t))
            })
            .collect();
        for h in hs {
            h.join().unwrap().unwrap();
        }
        create_dir_all(&target).unwrap();
    }
}
