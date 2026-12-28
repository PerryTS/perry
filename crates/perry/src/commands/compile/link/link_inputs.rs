//! What a link takes that this compiler does not hand it: the programs that
//! run, the start files, the C library. A session that ends a build before
//! the link ([`super::super::kept_build`]) has to know them.
//!
//! lld says what it read (`--dependency-file`), and the driver where it
//! looks. A file that comes into one of those directories could be found
//! first, so the directories' times count too. Of any other linker this is
//! not known, and no build stands for a later one.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use super::super::build_cache::{FileFingerprint, known_fingerprint};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::commands::compile) struct LinkInputs {
    /// Looked for on PATH by these names.
    programs: Vec<String>,
    files: Vec<PathBuf>,
    /// Where the driver and the linker look.
    dirs: Vec<PathBuf>,
}

/// [`LinkInputs`] as they are on disk.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::commands::compile) struct LinkInputState {
    programs: Vec<Option<PathBuf>>,
    files: Vec<FileFingerprint>,
    dirs: Vec<Option<SystemTime>>,
}

impl LinkInputs {
    #[cfg(test)]
    pub(in crate::commands::compile) fn of_file(file: PathBuf) -> Self {
        Self {
            files: vec![file],
            ..Self::default()
        }
    }

    pub(in crate::commands::compile) fn state(&self) -> io::Result<LinkInputState> {
        let programs: Vec<_> = self.programs.iter().map(|name| on_path(name)).collect();
        let files = programs.iter().flatten().chain(&self.files);
        Ok(LinkInputState {
            files: files
                .map(|path| known_fingerprint(path))
                .collect::<io::Result<_>>()?,
            dirs: self.dirs.iter().map(|dir| modified(dir)).collect(),
            programs,
        })
    }

    /// Did one of them change after `then`?
    pub(in crate::commands::compile) fn changed_since(&self, then: SystemTime) -> bool {
        let programs = self.programs.iter().filter_map(|name| on_path(name));
        let mut paths = programs
            .chain(self.files.iter().cloned())
            .chain(self.dirs.iter().cloned());
        paths.any(|path| modified(&path).is_some_and(|at| at >= then))
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
}

fn on_path(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        return Some(PathBuf::from(name));
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

/// Have the lld that `cmd` runs write down what it reads.
pub(super) fn ask(cmd: &mut Command, answer: &Path) {
    let mut arg = OsString::from("--dependency-file=");
    arg.push(answer);
    cmd.arg("-Xlinker").arg(arg);
}

/// What `cmd`, a link that has just succeeded, took. `made` are the files this
/// build made for it, in `cache_dir` or named; `tools` ran before it and
/// `library_dirs` were on its line. `None` when it cannot be told.
pub(super) fn answered(
    cmd: &Command,
    answer: &Path,
    made: &[PathBuf],
    cache_dir: &Path,
    tools: Vec<PathBuf>,
    library_dirs: Vec<PathBuf>,
) -> Option<LinkInputs> {
    let read = std::fs::read_to_string(answer).ok()?;
    let cwd = match cmd.get_current_dir() {
        Some(dir) => dir.to_path_buf(),
        None => std::env::current_dir().ok()?,
    };
    let real = |path: &Path| cwd.join(path).canonicalize().ok();
    let made = made.iter().map(|path| real(path));
    let made: std::collections::HashSet<PathBuf> = made.collect::<Option<_>>()?;
    let cache_dir = real(cache_dir)?;
    let mut files = tools;
    for name in prerequisites(&read)? {
        let path = real(Path::new(&name))?;
        if !made.contains(&path) && !path.starts_with(&cache_dir) {
            // The name as it is looked up: a link may come to lead elsewhere.
            files.push(cwd.join(name));
        }
    }
    let driver = cmd.get_program();
    let asked = |question: &str| {
        let mut ask = Command::new(driver);
        ask.args(super::extra_link_args()).arg(question);
        let out = ask.current_dir(&cwd).env("LC_ALL", "C").output().ok()?;
        let text = out.status.success().then_some(out.stdout)?;
        String::from_utf8(text).ok()
    };
    // The program between the driver and the linker, where there is one.
    let between = PathBuf::from(asked("-print-prog-name=collect2")?.trim());
    if between.is_absolute() {
        files.push(between);
    }
    let mut dirs: Vec<PathBuf> = asked("-print-search-dirs")?
        .lines()
        .filter_map(|line| line.split_once(": ="))
        .flat_map(|(_, dirs)| std::env::split_paths(dirs).collect::<Vec<_>>())
        .collect();
    if dirs.is_empty() {
        return None;
    }
    dirs.extend(library_dirs);
    let dirs = dirs.into_iter().map(|dir| cwd.join(dir)).collect();
    Some(LinkInputs {
        programs: vec![
            driver.to_str()?.to_string(),
            "ld.lld".to_string(),
            "strip".to_string(),
        ],
        files: sorted(files),
        dirs: sorted(dirs),
    })
}

fn sorted(mut paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.sort();
    paths.dedup();
    paths
}

/// The directories the line `args` names for libraries.
pub(super) fn library_dirs<'a>(args: impl Iterator<Item = &'a OsStr>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut next = false;
    for arg in args.filter_map(OsStr::to_str) {
        if next {
            dirs.push(PathBuf::from(arg));
        } else if let Some(dir) = arg.strip_prefix("-L").filter(|dir| !dir.is_empty()) {
            dirs.push(PathBuf::from(dir));
        }
        next = arg == "-L";
    }
    dirs
}

/// The prerequisites of the first rule of a make file as lld writes it: a
/// space in a name has a backslash before it and those before that one
/// doubled, `#` has one, `$` is doubled.
fn prerequisites(text: &str) -> Option<Vec<String>> {
    let mut names = vec![String::new()];
    let mut chars = text.chars().peekable();
    let mut slashes = 0usize;
    while let Some(c) = chars.next() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        let name = names.last_mut()?;
        let escaped = slashes % 2 == 1 && matches!(c, ' ' | '#' | '\n');
        let kept = if matches!(c, ' ' | '#') {
            slashes / 2
        } else {
            slashes
        };
        let kept = if c == '\n' {
            slashes.saturating_sub(1)
        } else {
            kept
        };
        name.extend(std::iter::repeat_n('\\', kept));
        slashes = 0;
        match c {
            ' ' | '#' if escaped => name.push(c),
            '\n' if !escaped => break,
            ' ' | '\n' => names.push(String::new()),
            '$' => {
                chars.next_if_eq(&'$');
                name.push('$');
            }
            c => name.push(c),
        }
    }
    names.retain(|name| !name.is_empty());
    let mut names = names.into_iter();
    // The output is the target of the rule.
    names.next().filter(|target| target.ends_with(':'))?;
    Some(names.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_lld_read_are_the_prerequisites_of_its_rule() {
        let text = "/o/a\\ b: \\\n  /usr/lib/crt1.o \\\n  /p\\ q/lib$$x\\#1.a \\\n  /w\\y/z.o\n\n/usr/lib/crt1.o:\n";
        assert_eq!(
            prerequisites(text).unwrap(),
            ["/usr/lib/crt1.o", "/p q/lib$x#1.a", "/w\\y/z.o"]
        );
        assert_eq!(prerequisites("no rule"), None);
    }

    #[test]
    fn library_directories_are_read_in_both_spellings() {
        let args = ["-La", "-L", "b", "-lc", "x.o"].map(OsStr::new);
        assert_eq!(
            library_dirs(args.into_iter()),
            ["a", "b"].map(PathBuf::from)
        );
    }

    #[test]
    fn a_file_a_directory_and_a_program_count() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        std::fs::create_dir(at("lib")).unwrap();
        for file in ["crt1.o", "cc"] {
            std::fs::write(at(file), "one").unwrap();
        }
        let inputs = LinkInputs {
            programs: vec![at("cc").to_str().unwrap().to_string()],
            files: vec![at("crt1.o")],
            dirs: vec![at("lib"), at("later")],
        };
        let before = inputs.state().unwrap();
        assert_eq!(inputs.state().unwrap(), before);
        for file in ["crt1.o", "cc"] {
            std::fs::write(at(file), "other").unwrap();
            assert_ne!(inputs.state().unwrap(), before, "{file}");
            std::fs::write(at(file), "one").unwrap();
            assert_eq!(inputs.state().unwrap(), before);
        }
        std::fs::create_dir(at("later")).unwrap();
        assert_ne!(inputs.state().unwrap(), before);
        assert!(inputs.changed_since(SystemTime::UNIX_EPOCH));
        std::fs::remove_file(at("crt1.o")).unwrap();
        assert!(inputs.state().is_err());
    }
}
