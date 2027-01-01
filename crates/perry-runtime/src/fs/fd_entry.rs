//! One entry of the descriptor registry and the I/O it supports.
use std::fs;
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};

/// One registered descriptor. The entry itself says who owns the descriptor:
/// a file the runtime opened (or a `dup` it made) closes on drop; a
/// descriptor the process inherited is only adopted and never closes on
/// drop, so thread teardown cannot close an fd the program still uses. An
/// embedded asset has no OS descriptor: it is the registry's bytes and an
/// offset.
pub(crate) enum FdEntry {
    Owned(fs::File),
    #[cfg(any(unix, windows))]
    Adopted(std::mem::ManuallyDrop<fs::File>),
    Embedded(Cursor<&'static [u8]>),
}

impl FdEntry {
    /// The entry as an owning `File`: dropping the result closes the
    /// descriptor. An explicit program close, or a socket taking the fd.
    pub(crate) fn into_file(self) -> Option<fs::File> {
        match self {
            FdEntry::Owned(file) => Some(file),
            #[cfg(unix)]
            FdEntry::Adopted(file) => Some(std::mem::ManuallyDrop::into_inner(file)),
            // The CRT owns the handle: its descriptor is what closes it.
            #[cfg(windows)]
            FdEntry::Adopted(file) => {
                use std::os::windows::io::AsRawHandle;
                let owned = file.try_clone().ok();
                let handle = file.as_raw_handle();
                for (fd, _) in super::inherited_crt_handles()
                    .into_iter()
                    .filter(|(_, inherited)| *inherited == handle)
                {
                    // SAFETY: the program gives up `fd`, which is open until now.
                    unsafe { libc::close(fd) };
                }
                owned
            }
            FdEntry::Embedded(_) => None,
        }
    }

    /// The OS file behind the entry; `None` for an embedded asset.
    pub(crate) fn os_file(&self) -> Option<&fs::File> {
        match self {
            FdEntry::Owned(file) => Some(file),
            #[cfg(any(unix, windows))]
            FdEntry::Adopted(file) => Some(file),
            FdEntry::Embedded(_) => None,
        }
    }

    pub(crate) fn is_embedded(&self) -> bool {
        matches!(self, FdEntry::Embedded(_))
    }

    /// node's `pread(2)`: the file stays where it stands.
    pub(crate) fn read_at(&mut self, buf: &mut [u8], position: u64) -> io::Result<usize> {
        #[cfg(unix)]
        if let Some(file) = self.os_file() {
            return std::os::unix::fs::FileExt::read_at(file, buf, position);
        }
        let stands = self.stream_position()?;
        self.seek(SeekFrom::Start(position))?;
        let read = self.read(buf);
        self.seek(SeekFrom::Start(stands))?;
        read
    }

    /// Writes at `position`, or where the file stands without one.
    pub(crate) fn writer_at(&mut self, position: Option<u64>) -> WriterAt<'_> {
        WriterAt {
            entry: self,
            position,
            written: 0,
        }
    }
}

/// A run of writes, each behind the one before. With a position it is node's
/// `pwrite(2)`: the file stays where it stands, and a file opened to append
/// takes the bytes where the system lets it (Linux appends them).
pub(crate) struct WriterAt<'a> {
    entry: &'a mut FdEntry,
    position: Option<u64>,
    written: u64,
}

impl WriterAt<'_> {
    /// The bytes that are in the file, also after a failure.
    pub(crate) fn written(&self) -> u64 {
        self.written
    }

    fn count(&mut self, written: usize) -> usize {
        self.written += written as u64;
        if let Some(position) = &mut self.position {
            *position += written as u64;
        }
        written
    }
}

impl Write for WriterAt<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = match self.position {
            Some(position) => {
                let file = self.entry.os_file();
                pwrite(
                    file.ok_or_else(super::errors::ebadf_os_error)?,
                    buf,
                    position,
                )?
            }
            None => self.entry.write(buf)?,
        };
        Ok(self.count(written))
    }

    fn write_vectored(&mut self, bufs: &[io::IoSlice<'_>]) -> io::Result<usize> {
        if self.position.is_some() {
            let first = bufs.iter().find(|buf| !buf.is_empty());
            return self.write(first.map_or(&[], |buf| &**buf));
        }
        let written = self.entry.write_vectored(bufs)?;
        Ok(self.count(written))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.entry.flush()
    }
}

#[cfg(unix)]
fn pwrite(file: &fs::File, buf: &[u8], position: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::write_at(file, buf, position)
}

#[cfg(windows)]
fn pwrite(mut file: &fs::File, buf: &[u8], position: u64) -> io::Result<usize> {
    // `seek_write` leaves the file behind what it wrote.
    let stands = file.stream_position();
    let written = std::os::windows::fs::FileExt::seek_write(file, buf, position);
    if let Ok(stands) = stands {
        let _ = file.seek(SeekFrom::Start(stands));
    }
    written.map_err(wrong_direction)
}

#[cfg(target_os = "wasi")]
fn pwrite(file: &fs::File, buf: &[u8], position: u64) -> io::Result<usize> {
    use std::os::fd::AsRawFd;
    let position = position as libc::off_t;
    // SAFETY: `buf` is readable for its length and the file keeps its fd.
    let written =
        unsafe { libc::pwrite(file.as_raw_fd(), buf.as_ptr().cast(), buf.len(), position) };
    usize::try_from(written).map_err(|_| io::Error::last_os_error())
}

impl From<fs::File> for FdEntry {
    fn from(file: fs::File) -> Self {
        FdEntry::Owned(file)
    }
}

/// A descriptor that is open for the other direction only. Windows says "access
/// denied"; libuv answers EBADF for a read or a write.
pub(super) fn wrong_direction(err: io::Error) -> io::Error {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_INVALID_FLAGS};
        if err.raw_os_error() == Some(ERROR_ACCESS_DENIED.cast_signed()) {
            return io::Error::from_raw_os_error(ERROR_INVALID_FLAGS.cast_signed());
        }
    }
    err
}

impl Read for FdEntry {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            FdEntry::Owned(file) => file.read(buf),
            #[cfg(any(unix, windows))]
            FdEntry::Adopted(file) => file.read(buf),
            FdEntry::Embedded(bytes) => bytes.read(buf),
        }
        .map_err(wrong_direction)
    }

    fn read_to_end(&mut self, buf: &mut Vec<u8>) -> io::Result<usize> {
        match self {
            FdEntry::Owned(file) => file.read_to_end(buf),
            #[cfg(any(unix, windows))]
            FdEntry::Adopted(file) => file.read_to_end(buf),
            FdEntry::Embedded(bytes) => bytes.read_to_end(buf),
        }
        .map_err(wrong_direction)
    }
}

impl Write for FdEntry {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            FdEntry::Owned(file) => file.write(buf),
            #[cfg(any(unix, windows))]
            FdEntry::Adopted(file) => file.write(buf),
            FdEntry::Embedded(_) => Err(super::errors::ebadf_os_error()),
        }
        .map_err(wrong_direction)
    }

    fn write_vectored(&mut self, bufs: &[io::IoSlice<'_>]) -> io::Result<usize> {
        match self {
            FdEntry::Owned(file) => file.write_vectored(bufs),
            #[cfg(any(unix, windows))]
            FdEntry::Adopted(file) => file.write_vectored(bufs),
            FdEntry::Embedded(_) => Err(super::errors::ebadf_os_error()),
        }
        .map_err(wrong_direction)
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            FdEntry::Owned(file) => file.flush(),
            #[cfg(any(unix, windows))]
            FdEntry::Adopted(file) => file.flush(),
            FdEntry::Embedded(_) => Ok(()),
        }
    }
}

impl Seek for FdEntry {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        match self {
            FdEntry::Owned(file) => file.seek(pos),
            #[cfg(any(unix, windows))]
            FdEntry::Adopted(file) => file.seek(pos),
            FdEntry::Embedded(bytes) => bytes.seek(pos),
        }
    }
}

#[cfg(test)]
#[path = "fd_entry_tests.rs"]
mod tests;
