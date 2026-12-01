//! One append-only file owns completed function texts. Slices retain no body
//! allocation; reads are explicit, bounded to one function or admitted unit.
use std::fs::File;
#[cfg(any(test, feature = "native-frontend-host"))]
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(any(test, feature = "native-frontend-host"))]
static NONCE: AtomicU64 = AtomicU64::new(0);

pub(crate) struct FunctionSpool {
    file: Mutex<Option<File>>,
    path: PathBuf,
    keep: bool,
    error: Mutex<Option<String>>,
    written: AtomicU64,
    largest_read: AtomicU64,
}

#[derive(Clone)]
pub(crate) struct SpoolSlice {
    store: Arc<FunctionSpool>,
    offset: u64,
    length: u64,
    checksum: u64,
}

fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

impl FunctionSpool {
    #[cfg(any(test, feature = "native-frontend-host"))]
    pub(crate) fn new() -> std::io::Result<Arc<Self>> {
        let nonce = NONCE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "perry_function_spool_{}_{}_{}.bin",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
            nonce
        ));
        let file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)?;
        Ok(Arc::new(Self {
            file: Mutex::new(Some(file)),
            path,
            keep: std::env::var_os("PERRY_LLVM_KEEP_IR").is_some(),
            error: Mutex::new(None),
            written: AtomicU64::new(0),
            largest_read: AtomicU64::new(0),
        }))
    }

    pub(crate) fn append(self: &Arc<Self>, bytes: &[u8]) -> std::io::Result<SpoolSlice> {
        let mut guard = self.file.lock().expect("function spool lock poisoned");
        let file = guard.as_mut().expect("live function spool");
        let offset = file.seek(SeekFrom::End(0))?;
        file.write_all(bytes)?;
        self.written
            .fetch_add(bytes.len() as u64, Ordering::Relaxed);
        Ok(SpoolSlice {
            store: Arc::clone(self),
            offset,
            length: bytes.len() as u64,
            checksum: checksum(bytes),
        })
    }

    /// Join slices without retaining a complete unit alongside its functions.
    pub(crate) fn append_joined(
        self: &Arc<Self>,
        pre: &str,
        slices: &[SpoolSlice],
        post: &str,
    ) -> std::io::Result<SpoolSlice> {
        let mut guard = self.file.lock().expect("function spool lock poisoned");
        let file = guard.as_mut().expect("live function spool");
        let offset = file.seek(SeekFrom::End(0))?;
        let mut end = offset;
        let mut hash = 0xcbf29ce484222325u64;
        let mut write = |file: &mut File, bytes: &[u8]| -> std::io::Result<()> {
            file.seek(SeekFrom::Start(end))?;
            file.write_all(bytes)?;
            end += bytes.len() as u64;
            for byte in bytes {
                hash = (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
            }
            Ok(())
        };
        write(file, pre.as_bytes())?;
        for slice in slices {
            if !Arc::ptr_eq(self, &slice.store) {
                return Err(std::io::Error::other("foreign function spool slice"));
            }
            let size = usize::try_from(slice.length)
                .map_err(|_| std::io::Error::other("function spool slice too large"))?;
            let mut bytes = vec![0; size];
            file.seek(SeekFrom::Start(slice.offset))?;
            file.read_exact(&mut bytes)?;
            if checksum(&bytes) != slice.checksum {
                return Err(std::io::Error::other("function spool checksum mismatch"));
            }
            self.largest_read.fetch_max(slice.length, Ordering::Relaxed);
            write(file, &bytes)?;
        }
        write(file, post.as_bytes())?;
        drop(write);
        self.written.fetch_add(end - offset, Ordering::Relaxed);
        Ok(SpoolSlice {
            store: Arc::clone(self),
            offset,
            length: end - offset,
            checksum: hash,
        })
    }

    /// A generic IR visitor cannot change its error type to io::Error. Keep a
    /// sticky failure, checked by the owning compilation before output commit.
    pub(crate) fn record_error(&self, error: impl std::fmt::Display) {
        self.error
            .lock()
            .expect("function spool error lock poisoned")
            .get_or_insert_with(|| error.to_string());
    }

    pub(crate) fn check(&self) -> anyhow::Result<()> {
        if let Some(error) = self
            .error
            .lock()
            .expect("function spool error lock poisoned")
            .as_ref()
        {
            anyhow::bail!("completed-function spool I/O failed: {error}");
        }
        Ok(())
    }

    pub(crate) fn bytes_written(&self) -> u64 {
        self.written.load(Ordering::Relaxed)
    }
    pub(crate) fn largest_read(&self) -> u64 {
        self.largest_read.load(Ordering::Relaxed)
    }
}

impl SpoolSlice {
    pub(crate) fn read(&self) -> std::io::Result<String> {
        let size = usize::try_from(self.length)
            .map_err(|_| std::io::Error::other("function spool slice too large"))?;
        let mut bytes = vec![0; size];
        let mut guard = self
            .store
            .file
            .lock()
            .expect("function spool lock poisoned");
        let file = guard.as_mut().expect("live function spool");
        file.seek(SeekFrom::Start(self.offset))?;
        file.read_exact(&mut bytes)?;
        if checksum(&bytes) != self.checksum {
            return Err(std::io::Error::other("function spool checksum mismatch"));
        }
        self.store
            .largest_read
            .fetch_max(self.length, Ordering::Relaxed);
        String::from_utf8(bytes).map_err(std::io::Error::other)
    }

    pub(crate) fn read_for_visitor(&self) -> String {
        match self.read() {
            Ok(text) => text,
            Err(error) => {
                self.store.record_error(error);
                String::new()
            }
        }
    }

    pub(crate) fn check(&self) -> anyhow::Result<()> {
        self.store.check()
    }
}

impl Drop for FunctionSpool {
    fn drop(&mut self) {
        // Windows cannot unlink an open file; close it before cleanup.
        if let Ok(file) = self.file.get_mut() {
            drop(file.take());
        }
        if !self.keep {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spool_join_is_exact_and_corruption_fails_closed() {
        let store = FunctionSpool::new().unwrap();
        let path = store.path.clone();
        let first = store.append(b"body one\n").unwrap();
        let second = store.append(b"body two\n").unwrap();
        let joined = store
            .append_joined("prefix\n", &[first.clone(), second], "suffix\n")
            .unwrap();
        assert_eq!(
            joined.read().unwrap(),
            "prefix\nbody one\nbody two\nsuffix\n"
        );
        {
            let mut guard = store.file.lock().unwrap();
            let file = guard.as_mut().unwrap();
            file.seek(SeekFrom::Start(first.offset)).unwrap();
            file.write_all(b"X").unwrap();
        }
        assert!(first.read().is_err());
        assert_eq!(first.read_for_visitor(), "");
        assert!(store.check().is_err());
        drop(first);
        drop(joined);
        let keep = store.keep;
        drop(store);
        if !keep {
            assert!(!path.exists());
        }
    }
}
