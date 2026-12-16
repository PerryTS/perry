//! The decoded form of a Node `PathLike` (#16806).
//!
//! Node hands a `Buffer` path's bytes to the syscall unchanged, so a name that
//! is not valid UTF-8 still names its file on Unix. A `String` cannot hold such
//! a name, and the decoder used to answer `None` for it, which most fs ops read
//! as "nothing to do" and reported success without a syscall. [`FsPath`] keeps
//! both spellings: `os` is the exact bytes for the syscall, `text` is the lossy
//! UTF-8 Node itself shows in error messages and `err.path`.
//!
//! `Deref<Target = str>` gives the text, so error building and the embedded
//! file table keep reading a `&str`; `AsRef<Path>` / `AsRef<OsStr>` give the
//! exact bytes, so every generic `std::fs` / `agent_state::fs` call reaches the
//! file Node would reach. A syscall that takes a `&str` must use
//! [`FsPath::as_path`] instead of the text.
use std::ffi::OsStr;
use std::fmt;
use std::ops::Deref;
use std::path::{Path, PathBuf};

pub(crate) struct FsPath {
    text: String,
    os: PathBuf,
}

impl FsPath {
    pub(crate) fn from_text(text: String) -> Self {
        let os = PathBuf::from(&text);
        Self { text, os }
    }

    /// A Buffer path. On Unix the bytes become the OS path as they are; on
    /// Windows, like Node, the path is their UTF-8 reading.
    pub(crate) fn from_bytes(bytes: &[u8]) -> Self {
        match std::str::from_utf8(bytes) {
            Ok(text) => Self::from_text(text.to_owned()),
            Err(_) => {
                let text = String::from_utf8_lossy(bytes).into_owned();
                #[cfg(unix)]
                let os = {
                    use std::os::unix::ffi::OsStrExt;
                    PathBuf::from(OsStr::from_bytes(bytes))
                };
                #[cfg(not(unix))]
                let os = PathBuf::from(&text);
                Self { text, os }
            }
        }
    }

    /// The exact path the syscall gets.
    pub(crate) fn as_path(&self) -> &Path {
        &self.os
    }

    /// The text Node shows for the path (lossy for a non-UTF-8 Buffer).
    pub(crate) fn into_text(self) -> String {
        self.text
    }

    /// The path as UTF-8, `None` for a non-UTF-8 Buffer: for surfaces that
    /// keep the path as text and open it later, which would otherwise reach a
    /// different file through the lossy spelling.
    pub(crate) fn into_utf8(self) -> Option<String> {
        (self.text.as_bytes() == self.os.as_os_str().as_encoded_bytes()).then_some(self.text)
    }

    /// The exact path, resolved against the agent's directory, as a C string
    /// for a raw syscall; `None` when it holds a NUL byte.
    pub(crate) fn os_c_string(&self) -> Option<std::ffi::CString> {
        let resolved = crate::agent_state::os_path(&self.os);
        std::ffi::CString::new(resolved.as_os_str().as_encoded_bytes()).ok()
    }
}

impl Deref for FsPath {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl AsRef<Path> for FsPath {
    fn as_ref(&self) -> &Path {
        &self.os
    }
}

impl AsRef<OsStr> for FsPath {
    fn as_ref(&self) -> &OsStr {
        self.os.as_os_str()
    }
}

impl fmt::Display for FsPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl fmt::Debug for FsPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.os, f)
    }
}

#[cfg(test)]
mod tests {
    use super::FsPath;

    #[test]
    fn a_non_utf8_buffer_keeps_its_bytes_for_the_syscall() {
        let path = FsPath::from_bytes(b"/tmp/f\xff.t");
        assert_eq!(
            &*path, "/tmp/f\u{fffd}.t",
            "the text is Node's lossy spelling"
        );
        #[cfg(unix)]
        assert_eq!(
            path.as_path().as_os_str().as_encoded_bytes(),
            b"/tmp/f\xff.t"
        );
        assert!(FsPath::from_bytes(b"/tmp/\xc3").into_utf8().is_none());
        assert_eq!(
            FsPath::from_bytes(b"/tmp/ok").into_utf8().as_deref(),
            Some("/tmp/ok")
        );
        assert_eq!(
            FsPath::from_text("/tmp/\u{e9}".into())
                .into_utf8()
                .as_deref(),
            Some("/tmp/\u{e9}")
        );
    }
}
