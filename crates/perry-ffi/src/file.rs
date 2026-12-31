//! Reading a file that the program opened, away from its own thread.

use std::fs::File;
use std::io::{self, Cursor};
use std::sync::Mutex;

/// A second descriptor, or the bytes of an embedded asset and where the
/// program's descriptor of it stands.
#[repr(C)]
struct RawSource {
    handle: isize,
    bytes: *const u8,
    len: usize,
    position: u64,
}

unsafe extern "C" {
    fn js_fs_open_on_pool(path: f64, callback: f64) -> f64;
    fn js_fs_filehandle_fd(value: f64) -> f64;
    fn js_fs_fd_source(fd: f64, out: *mut RawSource) -> i32;
}

/// `fs.open(path, "r", callback)` with the wait for a pipe's writer away from
/// the program's thread. Throws for a `path` that is none.
pub fn open_on_pool(path: f64, callback: f64) {
    unsafe { js_fs_open_on_pool(path, callback) };
}

/// The descriptor of a `FileHandle`, or `None` for another value.
pub fn handle_fd(value: f64) -> Option<f64> {
    let fd = unsafe { js_fs_filehandle_fd(value) };
    (!fd.is_nan()).then_some(fd)
}

/// A file of its own right: the program may close its descriptor meanwhile.
pub struct FileReader(Source);

enum Source {
    #[cfg_attr(not(any(unix, windows)), allow(dead_code))]
    File(File),
    Bytes(Mutex<Cursor<&'static [u8]>>),
}

impl FileReader {
    /// `None` when `fd` is not open.
    pub fn new(fd: f64) -> Option<Self> {
        let mut raw = RawSource {
            handle: 0,
            bytes: std::ptr::null(),
            len: 0,
            position: 0,
        };
        // SAFETY: the runtime fills the one kind that it answers with, and
        // gives the descriptor away. Embedded assets live as long as the program.
        unsafe {
            match js_fs_fd_source(fd, &mut raw) {
                #[cfg(unix)]
                1 => {
                    use std::os::fd::FromRawFd;
                    Some(Self(Source::File(File::from_raw_fd(raw.handle as i32))))
                }
                #[cfg(windows)]
                1 => {
                    use std::os::windows::io::{FromRawHandle, RawHandle};
                    let handle = raw.handle as RawHandle;
                    Some(Self(Source::File(File::from_raw_handle(handle))))
                }
                2 => {
                    let bytes = std::slice::from_raw_parts(raw.bytes, raw.len);
                    Some(Self::embedded(bytes, raw.position))
                }
                _ => None,
            }
        }
    }

    fn embedded(bytes: &'static [u8], position: u64) -> Self {
        let mut cursor = Cursor::new(bytes);
        cursor.set_position(position);
        Self(Source::Bytes(Mutex::new(cursor)))
    }

    /// Whether a read can wait for somebody who writes, as that of a pipe does.
    pub fn may_wait(&self) -> bool {
        match &self.0 {
            Source::File(file) => !file.metadata().is_ok_and(|it| it.is_file()),
            Source::Bytes(_) => false,
        }
    }

    /// At most `amount` bytes at `position`, or where the file stands without
    /// one. Empty at its end.
    pub fn read(&self, position: Option<u64>, amount: usize) -> io::Result<Vec<u8>> {
        let mut piece = vec![0; amount];
        let read = loop {
            match self.read_into(position, &mut piece) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                read => break read?,
            }
        };
        piece.truncate(read);
        Ok(piece)
    }

    fn read_into(&self, position: Option<u64>, piece: &mut [u8]) -> io::Result<usize> {
        match (&self.0, position) {
            (Source::File(file), None) => io::Read::read(&mut &*file, piece),
            #[cfg(unix)]
            (Source::File(file), Some(position)) => {
                std::os::unix::fs::FileExt::read_at(file, piece, position)
            }
            #[cfg(windows)]
            (Source::File(file), Some(position)) => {
                std::os::windows::fs::FileExt::seek_read(file, piece, position)
            }
            #[cfg(not(any(unix, windows)))]
            (Source::File(_), Some(_)) => Err(io::ErrorKind::Unsupported.into()),
            (Source::Bytes(cursor), position) => {
                let mut cursor = cursor.lock().unwrap_or_else(|e| e.into_inner());
                match position {
                    None => io::Read::read(&mut *cursor, piece),
                    Some(position) => {
                        let mut at = cursor.clone();
                        at.set_position(position);
                        io::Read::read(&mut at, piece)
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_embedded_asset_is_read_from_where_it_stands_to_its_end() {
        let reader = FileReader::embedded(b"abcdefg", 2);
        let read = |position, amount| reader.read(position, amount).unwrap();
        assert_eq!(read(None, 3), b"cde");
        // A read at a position leaves it where it stands.
        assert_eq!(read(Some(1), 2), b"bc");
        assert_eq!(read(None, 3), b"fg");
        assert!(read(None, 3).is_empty());
        assert!(read(Some(9), 3).is_empty());
    }
}
