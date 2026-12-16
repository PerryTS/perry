//! A map of strings kept in a file: one `key=value` line per entry.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Names the folder of this program, so that two programs never share a store.
pub fn app_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| Some(path.file_stem()?.to_string_lossy().into_owned()))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "app".to_string())
}

/// What protects the content of the file.
#[derive(Clone, Copy)]
pub struct Cipher {
    pub seal: fn(&[u8]) -> Option<Vec<u8>>,
    pub open: fn(&[u8]) -> Option<Vec<u8>>,
}

impl Cipher {
    pub const NONE: Self = Self {
        seal: |bytes| Some(bytes.to_vec()),
        open: |bytes| Some(bytes.to_vec()),
    };
}

pub struct FileStore {
    path: PathBuf,
    cipher: Cipher,
    values: HashMap<String, String>,
}

impl FileStore {
    /// The store at `path`. Until it is written, its values are those of `shared`: a file that
    /// every program used, with neither escapes nor a cipher. `shared` is only read.
    pub fn open(path: PathBuf, shared: &Path, cipher: Cipher) -> Self {
        let own = std::fs::read(&path)
            .ok()
            .and_then(|bytes| (cipher.open)(&bytes))
            .and_then(|bytes| String::from_utf8(bytes).ok());
        let values = match own {
            Some(contents) => entries(&contents)
                .map(|(key, value)| (unescape(key), unescape(value)))
                .collect(),
            None => entries(&std::fs::read_to_string(shared).unwrap_or_default())
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        };
        Self {
            path,
            cipher,
            values,
        }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    pub fn set(&mut self, key: &str, value: String) {
        self.values.insert(key.to_string(), value);
        self.save();
    }

    pub fn remove(&mut self, key: &str) {
        self.values.remove(key);
        self.save();
    }

    fn save(&self) {
        let contents: String = self
            .values
            .iter()
            .map(|(key, value)| format!("{}={}\n", escape(key, true), escape(value, false)))
            .collect();
        if let Some(sealed) = (self.cipher.seal)(contents.as_bytes()) {
            write_atomic(&self.path, &sealed);
        }
    }
}

fn entries(contents: &str) -> impl Iterator<Item = (&str, &str)> {
    contents.lines().filter_map(|line| line.split_once('='))
}

fn escape(text: &str, key: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '=' if key => out.push_str("\\e"),
            c => out.push(c),
        }
    }
    out
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next() {
                Some('n') => '\n',
                Some('r') => '\r',
                Some('e') => '=',
                Some(other) => other,
                None => '\\',
            },
            c => c,
        });
    }
    out
}

/// Write beside the file and rename, so that a crash never truncates the store.
fn write_atomic(path: &Path, bytes: &[u8]) {
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let beside = path.with_extension("tmp");
    if write_private(&beside, bytes).is_ok() && std::fs::rename(&beside, path).is_err() {
        let _ = write_private(path, bytes);
        let _ = std::fs::remove_file(&beside);
    }
}

/// Only this user may read the file, which can hold secrets.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_survive_being_reopened() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("app/store");
        let reversed = |bytes: &[u8]| Some(bytes.iter().rev().copied().collect());
        let cipher = Cipher {
            seal: reversed,
            open: reversed,
        };
        let open = || FileStore::open(path.clone(), Path::new(""), cipher);
        let mut store = open();
        store.set("a=b\\", "two\nlines\r = \\n".to_string());
        store.set("gone", String::new());
        store.remove("gone");
        let store = open();
        assert_eq!(store.get("a=b\\"), Some("two\nlines\r = \\n"));
        assert_eq!(store.get("gone"), None);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn the_shared_file_is_read_until_there_is_one_for_the_program() {
        let folder = tempfile::tempdir().unwrap();
        let shared = folder.path().join("shared");
        std::fs::write(&shared, "path=C:\\new=1\n").unwrap();
        let open = || FileStore::open(folder.path().join("own"), &shared, Cipher::NONE);
        let mut store = open();
        assert_eq!(store.get("path"), Some("C:\\new=1"));
        store.remove("path");
        assert_eq!(open().get("path"), None);
        assert_eq!(
            std::fs::read_to_string(&shared).unwrap(),
            "path=C:\\new=1\n"
        );
    }
}
