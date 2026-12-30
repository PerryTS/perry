//! The questions the compile asks the file system, and the answers it got.
//!
//! `perry dev` keeps a module's lowered form from one build to the next. That
//! is right as long as every file system question the module's work asked has
//! the same answer again: the text of its source, the manifests that govern
//! it, the files that were not there where an import was looked up. The work
//! asks through this module, which notes each question with its answer while a
//! [`capture`] is open on the thread. Outside a capture nothing is noted and
//! nothing is hashed.
//!
//! The work also reads what the modules before it left in the program. Those
//! questions join the same log as [`Question`] values ([`note_state`]).
//!
//! The build cache keeps a whole build. It rests on the file questions of
//! every thread, which a [`BuildLog`] holds.

use std::any::Any;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::Hash;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// One question about one path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Ask {
    IsFile,
    IsDir,
    Exists,
    /// The path without links.
    Canonical,
    /// The path without links, where that is another path.
    OtherName,
    Bytes,
    /// The names in a directory, in the order the system lists them.
    Listing,
    /// Does a name in the directory begin with the last part of the path?
    NameStart,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    Is(bool),
    Path(PathBuf),
    /// SHA-256 of the bytes or of the names.
    Content([u8; 32]),
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRead {
    pub ask: Ask,
    pub path: PathBuf,
    pub answer: Answer,
}

/// SHA-256 of an answer.
pub type Digest = [u8; 32];

/// One question about state that is not a file: of the program the compile
/// has collected so far. It is asked again with the function that read the
/// answer the first time.
pub trait Question: Send + Sync {
    /// Where it is asked, and about what.
    fn name(&self) -> String;
    /// The digest of the answer `state` gives now.
    fn again(&self, state: &dyn Any) -> Digest;
}

/// One entry of a log.
#[derive(Clone)]
pub enum Entry {
    File(FileRead),
    State(Arc<dyn Question>, Digest),
    /// What a value rests on that was worked out once and is used by many.
    Shared(Arc<[Entry]>),
    /// A line the work told the user: not a question, but told again where the
    /// work is taken over.
    Told(Arc<Line>),
}

/// A line for the user, told with [`say!`](crate::say) and its relatives.
#[derive(Debug)]
pub struct Line {
    pub text: String,
    /// Goes to the standard output, not to the error output.
    pub to_output: bool,
    /// One build tells it once, however many modules have it: what to tell it
    /// apart from others by.
    pub once: Option<String>,
    pub warning: Option<Warning>,
}

/// What makes two warnings the same one, and where this one is.
#[derive(Debug)]
pub struct Warning {
    pub same: String,
    pub place: String,
}

/// One warning of the build so far.
struct Counted {
    same: String,
    text: String,
    to_output: bool,
    places: BTreeSet<String>,
}

impl Counted {
    fn text(&self) -> String {
        match self.places.len() - 1 {
            0 => self.text.clone(),
            1 => format!("{} (and 1 more place)", self.text),
            more => format!("{} (and {more} more places)", self.text),
        }
    }
}

/// The warnings a [`WarningCount`] holds back, in the order they came.
static COUNTED: Mutex<Option<Vec<Counted>>> = Mutex::new(None);

/// Prints every warning told while it lives once, at its end, with the number
/// of further places it has.
/// One inside another leaves its warnings to the outer one.
pub struct WarningCount {
    outer: bool,
}

pub fn count_warnings() -> WarningCount {
    let mut counted = COUNTED.lock().unwrap_or_else(PoisonError::into_inner);
    let outer = counted.is_none();
    counted.get_or_insert_default();
    WarningCount { outer }
}

impl WarningCount {
    fn take(&self) -> Vec<Counted> {
        let mut counted = COUNTED.lock().unwrap_or_else(PoisonError::into_inner);
        self.outer
            .then(|| counted.take())
            .flatten()
            .unwrap_or_default()
    }
}

impl Drop for WarningCount {
    fn drop(&mut self) {
        for warning in self.take() {
            show(&warning.text(), warning.to_output);
        }
    }
}

fn show(text: &str, to_output: bool) {
    match to_output {
        true => println!("{text}"),
        false => eprintln!("{text}"),
    }
}

/// What a build told, by what tells its lines apart.
struct Told {
    build: u64,
    lines: BTreeSet<String>,
}

static TOLD: Mutex<Told> = Mutex::new(Told {
    build: 0,
    lines: BTreeSet::new(),
});

thread_local! {
    /// The lines this thread printed since [`take_told`].
    static PRINTED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Is this the first `line` of the build?
fn is_first(line: &str) -> bool {
    let build = BUILD.load(Ordering::Relaxed);
    let mut told = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    if told.build != build {
        told.build = build;
        told.lines.clear();
    }
    told.lines.insert(line.to_owned())
}

/// Print `line`, and note it for the work that is captured.
pub fn tell(line: Line) {
    line.print(line.once.as_deref());
    if capturing() {
        push(Entry::Told(Arc::new(line)));
    }
}

/// Print the lines of a log whose work is taken over.
pub fn tell_again(log: &[Entry]) {
    fn visit(log: &[Entry], shared: bool) {
        for entry in log {
            match entry {
                Entry::Shared(part) => visit(part, true),
                Entry::Told(line) => {
                    // The build works a shared value out once.
                    let shared = shared.then_some(line.text.as_str());
                    line.print(line.once.as_deref().or(shared));
                }
                Entry::File(_) | Entry::State(..) => {}
            }
        }
    }
    visit(log, false);
}

/// The lines this thread printed since the last call, or since the build
/// began.
pub fn take_told() -> Vec<String> {
    PRINTED.with(RefCell::take)
}

impl Line {
    fn print(&self, once: Option<&str>) {
        if !is_first(once.unwrap_or(&self.text)) && once.is_some() {
            return;
        }
        PRINTED.with(|printed| printed.borrow_mut().push(self.text.clone()));
        if !self.count() {
            show(&self.text, self.to_output);
        }
    }

    /// False when this is no warning, or nothing counts them now.
    fn count(&self) -> bool {
        let Some(Warning { same, place }) = &self.warning else {
            return false;
        };
        let mut counted = COUNTED.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(counted) = counted.as_mut() else {
            return false;
        };
        match counted.iter_mut().find(|known| known.same == *same) {
            Some(known) => {
                known.places.insert(place.clone());
            }
            None => counted.push(Counted {
                same: same.clone(),
                text: self.text.clone(),
                to_output: self.to_output,
                places: BTreeSet::from([place.clone()]),
            }),
        }
        true
    }
}

/// `eprintln!` for what a module's work tells the user: a rebuild that takes
/// the work over tells it again.
#[macro_export]
macro_rules! say {
    ($($line:tt)*) => {
        $crate::reads::tell($crate::reads::Line {
            text: format!($($line)*),
            to_output: false,
            once: None,
            warning: None,
        })
    };
}

/// [`say!`](crate::say) on the standard output.
#[macro_export]
macro_rules! say_output {
    ($($line:tt)*) => {
        $crate::reads::tell($crate::reads::Line {
            text: format!($($line)*),
            to_output: true,
            once: None,
            warning: None,
        })
    };
}

/// [`say!`](crate::say) for a warning: a build prints those that are the same
/// once, with the number of further places. Without `same` and `at`, the same
/// text is the same warning at the same place.
#[macro_export]
macro_rules! warn {
    (same: $same:expr, at: $place:expr, $($line:tt)*) => {
        $crate::reads::tell($crate::reads::Line {
            text: format!($($line)*),
            to_output: false,
            once: None,
            warning: Some($crate::reads::Warning { same: $same, place: $place }),
        })
    };
    ($($line:tt)*) => {{
        let text = format!($($line)*);
        $crate::warn!(same: text.clone(), at: String::new(), "{text}")
    }};
}

/// [`warn!`](crate::warn) on the standard output.
#[macro_export]
macro_rules! warn_output {
    ($($line:tt)*) => {{
        let text = format!($($line)*);
        $crate::reads::tell($crate::reads::Line {
            warning: Some($crate::reads::Warning {
                same: text.clone(),
                place: String::new(),
            }),
            text,
            to_output: true,
            once: None,
        })
    }};
}

/// [`say!`](crate::say) for a line a build tells once, whichever module comes
/// first.
#[macro_export]
macro_rules! say_once {
    ($($line:tt)*) => {{
        let text = format!($($line)*);
        $crate::reads::tell($crate::reads::Line {
            once: Some(text.clone()),
            text,
            to_output: false,
            warning: None,
        })
    }};
}

thread_local! {
    /// The open captures of this thread, the innermost last.
    static OPEN: RefCell<Vec<Vec<Entry>>> = const { RefCell::new(Vec::new()) };
}

pub fn capturing() -> bool {
    OPEN.with(|open| !open.borrow().is_empty())
}

fn note(ask: Ask, path: &Path, answer: impl FnOnce() -> Answer) {
    let capturing = capturing();
    if !capturing && !BuildLog::wants(ask, path) {
        return;
    }
    let answer = answer();
    BuildLog::note(ask, path, &answer);
    if capturing {
        push(Entry::File(FileRead {
            ask,
            path: path.to_path_buf(),
            answer,
        }));
    }
}

/// The file questions of a build, asked on any thread and inside a capture or
/// not, each with the first answer it got.
#[derive(Debug)]
pub struct BuildLog(Arc<Mutex<Asked>>);

type Asked = HashMap<PathBuf, Vec<(Ask, Answer)>>;

/// The logs that are open: more than one when builds run side by side. Each
/// has the questions of all, as a thread does not say whose work it does.
static LOGS: Mutex<Vec<Arc<Mutex<Asked>>>> = Mutex::new(Vec::new());
/// How many they are, to ask without the lock.
static OPEN_LOGS: AtomicUsize = AtomicUsize::new(0);

impl BuildLog {
    pub fn open() -> Self {
        let log = Arc::new(Mutex::new(Asked::new()));
        let mut logs = LOGS.lock().unwrap_or_else(PoisonError::into_inner);
        logs.push(Arc::clone(&log));
        OPEN_LOGS.store(logs.len(), Ordering::SeqCst);
        Self(log)
    }

    fn each(mut visit: impl FnMut(&mut Asked)) {
        if OPEN_LOGS.load(Ordering::SeqCst) == 0 {
            return;
        }
        let logs = LOGS.lock().unwrap_or_else(PoisonError::into_inner);
        for log in logs.iter() {
            visit(&mut log.lock().unwrap_or_else(PoisonError::into_inner));
        }
    }

    /// Is there a log without this question?
    fn wants(ask: Ask, path: &Path) -> bool {
        let mut wanted = false;
        Self::each(|asked| {
            let known = asked.get(path);
            wanted |= !known.is_some_and(|known| known.iter().any(|(of, _)| *of == ask));
        });
        wanted
    }

    fn note(ask: Ask, path: &Path, answer: &Answer) {
        Self::each(|asked| match asked.get_mut(path) {
            Some(known) if known.iter().any(|(of, _)| *of == ask) => {}
            Some(known) => known.push((ask, answer.clone())),
            None => {
                asked.insert(path.to_owned(), vec![(ask, answer.clone())]);
            }
        });
    }

    /// The build wrote the file at `path` itself: what it answered before is
    /// void.
    fn written(path: &Path) {
        Self::each(|asked| {
            for (ask, answer) in asked.get_mut(path).into_iter().flatten() {
                *answer = FileRead::now(*ask, path);
            }
        });
        Self::made(path);
    }

    /// The build made `path`, and the directories above it that were not
    /// there: a directory that differs from what was answered in nothing else
    /// answers as it does now.
    pub fn made(path: &Path) {
        Self::each(|asked| {
            for made in path.ancestors() {
                let (Some(above), Some(name)) = (made.parent(), made.file_name()) else {
                    return;
                };
                let Some(known) = asked.get_mut(above) else {
                    continue;
                };
                let Ok(entries) = std::fs::read_dir(above) else {
                    continue;
                };
                let of_others =
                    |entry: &io::Result<_>| !matches!(entry, Ok(entry) if is_named(entry, name));
                let others: Vec<_> = entries.filter(of_others).collect();
                let listed = listing(&others);
                for (ask, answer) in known {
                    let was_there = *ask == Ask::Listing && *answer == listed;
                    let was_absent = matches!(answer, Answer::Is(false) | Answer::Failed);
                    if was_there || (was_absent && others.is_empty()) {
                        *answer = FileRead::now(*ask, above);
                    }
                }
            }
        });
    }

    /// The questions so far, by path. Those about a relative path are about
    /// the one it stands for in this process.
    pub fn questions(&self) -> io::Result<Vec<FileRead>> {
        let asked = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut questions = Vec::new();
        for (path, known) in asked.iter() {
            // An empty path names nothing, wherever it is asked about.
            let path = match path.as_os_str().is_empty() {
                true => path.clone(),
                false => std::path::absolute(path)?,
            };
            questions.extend(known.iter().map(|(ask, answer)| FileRead {
                ask: *ask,
                path: path.clone(),
                answer: answer.clone(),
            }));
        }
        questions.sort_by(|a, b| (&a.path, a.ask as u8).cmp(&(&b.path, b.ask as u8)));
        questions.dedup();
        Ok(questions)
    }
}

impl Drop for BuildLog {
    fn drop(&mut self) {
        let mut logs = LOGS.lock().unwrap_or_else(PoisonError::into_inner);
        logs.retain(|log| !Arc::ptr_eq(log, &self.0));
        OPEN_LOGS.store(logs.len(), Ordering::SeqCst);
    }
}

fn push(entry: Entry) {
    OPEN.with(|open| {
        if let Some(innermost) = open.borrow_mut().last_mut() {
            innermost.push(entry);
        }
    });
}

/// Visit the questions of `log`, those of a shared part once per `seen`.
pub fn each<'l>(
    log: &'l [Entry],
    seen: &mut HashSet<*const Entry>,
    visit: &mut impl FnMut(&'l Entry),
) {
    for entry in log {
        match entry {
            Entry::Shared(part) => {
                if seen.insert(part.as_ptr()) {
                    each(part, seen, visit);
                }
            }
            entry => visit(entry),
        }
    }
}

/// Note a question about the program and the digest of its answer.
pub fn note_state(asked: impl FnOnce() -> (Arc<dyn Question>, Digest)) {
    if capturing() {
        let (question, answer) = asked();
        push(Entry::State(question, answer));
    }
}

/// What a kept value rests on: noted again for each use of the value.
#[derive(Clone, Default)]
pub struct Evidence(Option<Arc<[Entry]>>);

impl Evidence {
    /// Run `work`, and keep what it asked when `recording`. The open capture
    /// does not see it before [`Self::note`].
    pub fn of<R>(recording: bool, work: impl FnOnce() -> R) -> (R, Self) {
        if !recording {
            return (work(), Self(None));
        }
        let (result, log) = capture(work);
        (result, Self(Some(log.into())))
    }

    /// All it rests on.
    pub fn log(&self) -> &[Entry] {
        self.0.as_deref().unwrap_or_default()
    }

    /// The value is used here.
    pub fn note(&self) {
        if let Some(log) = self.0.as_ref().filter(|log| !log.is_empty()) {
            push(Entry::Shared(Arc::clone(log)));
        }
    }

    /// The file questions, when the value rests on nothing else: it asked
    /// nothing of the program and told the user nothing.
    pub fn files(&self) -> Option<Vec<&FileRead>> {
        let mut files = Some(Vec::new());
        each(
            self.0.as_deref()?,
            &mut HashSet::new(),
            &mut |entry| match (entry, &mut files) {
                (Entry::File(read), Some(files)) => files.push(read),
                _ => files = None,
            },
        );
        files
    }

    /// Does anything else, a log or another evidence, still rest on this?
    pub fn is_shared(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|log| Arc::strong_count(log) > 1)
    }
}

/// Run `work` and return what it asked. An outer capture does not see it.
pub fn capture<R>(work: impl FnOnce() -> R) -> (R, Vec<Entry>) {
    /// Closes the capture when `work` unwinds too.
    struct Close;
    impl Drop for Close {
        fn drop(&mut self) {
            OPEN.with(|open| open.borrow_mut().pop());
        }
    }
    OPEN.with(|open| open.borrow_mut().push(Vec::new()));
    let close = Close;
    let result = work();
    let reads = OPEN.with(|open| open.borrow_mut().last_mut().map(std::mem::take));
    drop(close);
    (result, reads.unwrap_or_default())
}

/// Run `work` that answers one question, which the caller notes: what it reads
/// on the way are no questions of their own. The lines it told stay noted.
pub fn within_question<R>(work: impl FnOnce() -> R) -> R {
    fn told(log: Vec<Entry>) -> Vec<Entry> {
        let mut lines = Vec::new();
        for entry in log {
            match entry {
                Entry::Told(_) => lines.push(entry),
                Entry::Shared(part) => {
                    let shared = told(part.to_vec());
                    if !shared.is_empty() {
                        lines.push(Entry::Shared(shared.into()));
                    }
                }
                Entry::File(_) | Entry::State(..) => {}
            }
        }
        lines
    }
    if !capturing() {
        return work();
    }
    let (result, log) = capture(work);
    told(log).into_iter().for_each(push);
    result
}

/// The digest of a value by its `Hash`.
pub fn digest_of(value: &(impl Hash + ?Sized)) -> Digest {
    struct Feed(Sha256);
    impl std::hash::Hasher for Feed {
        fn write(&mut self, bytes: &[u8]) {
            self.0.update(bytes);
        }
        fn finish(&self) -> u64 {
            0
        }
    }
    let mut feed = Feed(Sha256::new());
    value.hash(&mut feed);
    feed.0.finalize().into()
}

/// The digest of a value by its `Debug` text, which must not depend on the
/// order of an unordered collection.
pub fn digest_of_text(value: &(impl std::fmt::Debug + ?Sized)) -> Digest {
    /// The text comes in pieces of a few bytes: hashed by the buffer.
    struct Feed {
        hash: Sha256,
        text: String,
    }
    const BUFFER: usize = 4096;
    impl std::fmt::Write for Feed {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            if self.text.len() + text.len() > BUFFER {
                self.hash.update(&self.text);
                self.text.clear();
                if text.len() > BUFFER {
                    self.hash.update(text);
                    return Ok(());
                }
            }
            self.text.push_str(text);
            Ok(())
        }
    }
    let mut feed = Feed {
        hash: Sha256::new(),
        text: String::new(),
    };
    let _ = std::fmt::Write::write_fmt(&mut feed, format_args!("{value:?}"));
    feed.hash.update(&feed.text);
    feed.hash.finalize().into()
}

fn content(bytes: &[u8]) -> Answer {
    Answer::Content(Sha256::digest(bytes).into())
}

/// The questions about a path itself, noted.
pub trait AskPath {
    fn ask_is_file(&self) -> bool;
    fn ask_is_dir(&self) -> bool;
    fn ask_exists(&self) -> bool;
    fn ask_canonicalize(&self) -> io::Result<PathBuf>;
    /// The path without links, where that is another path. None as well for a
    /// file that is not there (yet).
    fn ask_other_name(&self) -> Option<PathBuf>;
    /// Does the directory have a name that begins with the last part of this
    /// path? Unlike a listing, other names do not change the answer.
    fn ask_name_start(&self) -> bool;
}

impl AskPath for Path {
    fn ask_is_file(&self) -> bool {
        let is = self.is_file();
        note(Ask::IsFile, self, || Answer::Is(is));
        is
    }

    fn ask_is_dir(&self) -> bool {
        let is = self.is_dir();
        note(Ask::IsDir, self, || Answer::Is(is));
        is
    }

    fn ask_exists(&self) -> bool {
        let is = self.exists();
        note(Ask::Exists, self, || Answer::Is(is));
        is
    }

    fn ask_canonicalize(&self) -> io::Result<PathBuf> {
        let result = std::fs::canonicalize(self);
        note(Ask::Canonical, self, || match &result {
            Ok(path) => Answer::Path(path.clone()),
            Err(_) => Answer::Failed,
        });
        result
    }

    fn ask_other_name(&self) -> Option<PathBuf> {
        let answer = FileRead::now(Ask::OtherName, self);
        let other = match &answer {
            Answer::Path(path) => Some(path.clone()),
            _ => None,
        };
        note(Ask::OtherName, self, || answer);
        other
    }

    fn ask_name_start(&self) -> bool {
        let begins = name_begins(self);
        note(Ask::NameStart, self, || Answer::Is(begins));
        begins
    }
}

fn name_begins(path: &Path) -> bool {
    let (Some(directory), Some(start)) = (path.parent(), path.file_name()) else {
        return false;
    };
    std::fs::read_dir(directory).is_ok_and(|mut entries| {
        entries.any(|entry| {
            entry.is_ok_and(|entry| {
                let name = entry.file_name();
                name.as_encoded_bytes()
                    .starts_with(start.as_encoded_bytes())
            })
        })
    })
}

pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let path = path.as_ref();
    let result = std::fs::read(path);
    note(Ask::Bytes, path, || match &result {
        Ok(bytes) => content(bytes),
        Err(_) => Answer::Failed,
    });
    result
}

pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    let path = path.as_ref();
    let result = std::fs::read_to_string(path);
    note(Ask::Bytes, path, || match &result {
        Ok(text) => content(text.as_bytes()),
        // Bytes that are not UTF-8 are an answer that can change too.
        Err(_) => FileRead::now(Ask::Bytes, path),
    });
    result
}

/// Counts the inputs the compile wrote itself.
static WRITTEN: AtomicU64 = AtomicU64::new(0);

/// The work wrote this file itself: what it left there has to be there again.
pub fn note_written(path: impl AsRef<Path>) {
    let path = path.as_ref();
    WRITTEN.fetch_add(1, Ordering::Relaxed);
    BuildLog::written(path);
    note(Ask::Bytes, path, || FileRead::now(Ask::Bytes, path));
}

/// The entries of a directory. Those the system cannot name are left out.
pub fn read_dir(path: impl AsRef<Path>) -> io::Result<Vec<std::fs::DirEntry>> {
    Ok(read_dir_entries(path)?.into_iter().flatten().collect())
}

/// The entries of a directory, each as the system gave it.
pub fn read_dir_entries(path: impl AsRef<Path>) -> io::Result<Vec<io::Result<std::fs::DirEntry>>> {
    let path = path.as_ref();
    let result = std::fs::read_dir(path).map(|entries| entries.collect::<Vec<_>>());
    note(Ask::Listing, path, || match &result {
        Ok(entries) => listing(entries),
        Err(_) => Answer::Failed,
    });
    result
}

fn is_named(entry: &std::fs::DirEntry, name: &std::ffi::OsStr) -> bool {
    entry.file_name() == name
}

fn listing(entries: &[io::Result<std::fs::DirEntry>]) -> Answer {
    let mut names = Sha256::new();
    for entry in entries {
        let Ok(entry) = entry else {
            names.update([u8::MAX]);
            continue;
        };
        let kind = entry.file_type().map_or(0u8, |kind| {
            1 + kind.is_dir() as u8 + 2 * kind.is_symlink() as u8
        });
        names.update([kind]);
        names.update(entry.file_name().as_encoded_bytes());
        names.update([0]);
    }
    Answer::Content(names.finalize().into())
}

impl FileRead {
    /// Does the file system still answer as it did?
    pub fn holds(&self) -> bool {
        Self::now(self.ask, &self.path) == self.answer
    }

    /// What the file system answers now.
    fn now(ask: Ask, path: &Path) -> Answer {
        match ask {
            Ask::IsFile => Answer::Is(path.is_file()),
            Ask::IsDir => Answer::Is(path.is_dir()),
            Ask::Exists => Answer::Is(path.exists()),
            Ask::Canonical => std::fs::canonicalize(path).map_or(Answer::Failed, Answer::Path),
            Ask::OtherName => match std::fs::canonicalize(path) {
                Ok(other) if other != path => Answer::Path(other),
                _ => Answer::Failed,
            },
            Ask::Bytes => std::fs::read(path).map_or(Answer::Failed, |bytes| content(&bytes)),
            Ask::Listing => std::fs::read_dir(path).map_or(Answer::Failed, |entries| {
                listing(&entries.collect::<Vec<_>>())
            }),
            Ask::NameStart => Answer::Is(name_begins(path)),
        }
    }
}

/// The answers of one build, each asked for once, and again once the compile
/// wrote an input ([`note_written`]).
#[derive(Default)]
pub struct Answers {
    written: u64,
    known: HashMap<PathBuf, Vec<(Ask, Answer)>>,
}

impl Answers {
    /// Does the file system still answer as it did for `read`?
    pub fn agrees(&mut self, read: &FileRead) -> bool {
        let written = WRITTEN.load(Ordering::Relaxed);
        if self.written != written {
            self.written = written;
            self.known.clear();
        }
        if let Some(known) = self.known.get(&read.path)
            && let Some((_, answer)) = known.iter().find(|(ask, _)| *ask == read.ask)
        {
            return *answer == read.answer;
        }
        let answer = FileRead::now(read.ask, &read.path);
        BuildLog::note(read.ask, &read.path, &answer);
        let same = answer == read.answer;
        self.known
            .entry(read.path.clone())
            .or_default()
            .push((read.ask, answer));
        same
    }
}

static BUILD: AtomicU64 = AtomicU64::new(0);

/// A build of a process that makes several starts: no [`Remembered`] value of
/// an earlier one counts.
pub fn begin_build() {
    BUILD.fetch_add(1, Ordering::Relaxed);
    take_told();
}

/// Values worked out from files, kept for the rest of a build. A value is
/// handed out together with the questions its computation asked.
pub struct Remembered<K, V> {
    values: Mutex<HashMap<K, Kept<V>>>,
}

struct Kept<V> {
    build: u64,
    evidence: Evidence,
    value: V,
}

impl<K, V> Default for Remembered<K, V> {
    fn default() -> Self {
        Self {
            values: Mutex::default(),
        }
    }
}

impl<K: Eq + Hash, V: Clone> Remembered<K, V> {
    /// The value of `key`, from `compute` the first time.
    pub fn get_or(&self, key: K, compute: impl FnOnce() -> V) -> V {
        let build = BUILD.load(Ordering::Relaxed);
        let lock = || self.values.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(kept) = lock().get(&key).filter(|kept| kept.build == build) {
            // One computed outside a capture has no evidence to hand on.
            if !capturing() || kept.evidence.0.is_some() {
                kept.evidence.note();
                return kept.value.clone();
            }
        }
        let (value, evidence) = Evidence::of(capturing(), compute);
        evidence.note();
        let kept = Kept {
            build,
            evidence,
            value: value.clone(),
        };
        lock().insert(key, kept);
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Held by the tests that need the build to stay the same one.
    static ONE_BUILD: Mutex<()> = Mutex::new(());

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("perry-reads-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn files(log: &[Entry]) -> Vec<FileRead> {
        let mut files = Vec::new();
        each(log, &mut HashSet::new(), &mut |entry| match entry {
            Entry::File(read) => files.push(read.clone()),
            _ => panic!("a file question"),
        });
        files
    }

    #[test]
    fn a_question_agrees_until_its_answer_changes() {
        let dir = scratch("agree");
        let file = dir.join("a.ts");
        std::fs::write(&file, "1").unwrap();
        let ((), reads) = capture(|| {
            assert_eq!(read_to_string(&file).unwrap(), "1");
            assert!(!dir.join("b.ts").ask_is_file());
            assert!(dir.join("b.ts").ask_canonicalize().is_err());
            assert_eq!(read_dir(&dir).unwrap().len(), 1);
        });
        let reads = files(&reads);
        assert_eq!(reads.len(), 4);
        let agree = || {
            let mut answers = Answers::default();
            reads.iter().map(|r| answers.agrees(r)).collect::<Vec<_>>()
        };
        assert_eq!(agree(), [true; 4]);
        std::fs::write(&file, "2").unwrap();
        assert_eq!(agree(), [false, true, true, true]);
        std::fs::write(&file, "1").unwrap();
        std::fs::write(dir.join("b.ts"), "").unwrap();
        assert_eq!(agree(), [true, false, false, false]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn other_names_do_not_change_whether_one_begins_so() {
        let dir = scratch("name-start");
        let ((), log) = capture(|| {
            assert!(!dir.join("card").ask_name_start());
            assert!(!dir.join("gone/card").ask_name_start());
        });
        let [here, gone] = files(&log).try_into().unwrap();
        std::fs::create_dir(dir.join(".cache")).unwrap();
        std::fs::create_dir(dir.join("car")).unwrap();
        std::fs::create_dir(dir.join("gone")).unwrap();
        assert!(here.holds() && gone.holds());
        std::fs::create_dir(dir.join("cardinal")).unwrap();
        std::fs::create_dir(dir.join("gone/card")).unwrap();
        assert!(!here.holds() && !gone.holds());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_build_log_has_the_questions_of_every_thread_and_capture() {
        let dir = scratch("build-log");
        let [here, inside, apart, again] = ["1", "2", "3", "4"].map(|name| dir.join(name));
        let made = dir.join("made/file");
        let log = BuildLog::open();
        here.ask_is_file();
        capture(|| inside.ask_exists());
        std::thread::scope(|threads| {
            threads.spawn(|| assert!(read(&apart).is_err()));
        });
        // A kept value is asked about, not worked out again.
        let kept = FileRead {
            ask: Ask::IsDir,
            path: again.clone(),
            answer: Answer::Is(false),
        };
        assert!(Answers::default().agrees(&kept));
        made.ask_is_file();
        dir.join("made").ask_exists();
        let ours = || {
            let mut questions = log.questions().unwrap();
            // Other tests of the process ask too.
            questions.retain(|read| read.path.starts_with(&dir));
            questions
        };
        let asked: Vec<_> = ours()
            .into_iter()
            .map(|read| (read.path, read.ask))
            .collect();
        let expected = [
            (here.clone(), Ask::IsFile),
            (inside, Ask::Exists),
            (apart, Ask::Bytes),
            (again, Ask::IsDir),
            (dir.join("made"), Ask::Exists),
            (made.clone(), Ask::IsFile),
        ];
        assert_eq!(asked, expected);
        assert!(ours().iter().all(FileRead::holds));

        // What the build makes itself is there the next time.
        std::fs::create_dir(dir.join("made")).unwrap();
        std::fs::write(&made, "made").unwrap();
        note_written(&made);
        assert!(ours().iter().all(FileRead::holds));
        // A directory it adds to is the same but for that, and one that got
        // something else beside it is not.
        read_dir(&dir).unwrap();
        let others = dir.join("others");
        others.ask_is_dir();
        std::fs::create_dir_all(dir.join("cache/kept")).unwrap();
        BuildLog::made(&dir.join("cache/kept"));
        assert!(ours().iter().all(FileRead::holds));
        std::fs::create_dir_all(others.join("cache")).unwrap();
        std::fs::write(others.join("else"), "").unwrap();
        BuildLog::made(&others.join("cache"));
        let moved = |read: &FileRead| !read.holds();
        let of_others: Vec<_> = ours().into_iter().filter(moved).collect();
        assert!(of_others.iter().any(|read| read.path == others));
        // What comes from elsewhere is another answer, also when the build
        // meets it later on.
        std::fs::write(&here, "").unwrap();
        assert!(here.ask_is_file());
        let moved = ours().into_iter().filter(moved).map(|read| read.path);
        assert_eq!(
            moved.collect::<BTreeSet<_>>(),
            [dir.clone(), here, others].into()
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_remembered_value_brings_its_questions_along() {
        let _build = ONE_BUILD.lock();
        let kept = Remembered::<u32, bool>::default();
        let missing = Path::new("/perry-reads-no-such-file");
        // Computed where nobody listens, it is computed again for a capture.
        assert!(!kept.get_or(1, || missing.ask_is_file()));
        let (_, first) = capture(|| kept.get_or(1, || missing.ask_is_file()));
        let (_, second) = capture(|| kept.get_or(1, || unreachable!("kept")));
        assert_eq!(files(&first).len(), 1);
        assert_eq!(files(&first), files(&second));
    }

    #[test]
    fn a_line_is_told_again_and_a_shared_one_once() {
        let _build = ONE_BUILD.lock();
        begin_build();
        let ((), log) = capture(|| {
            crate::say!("twice");
            crate::say!("twice");
            let ((), shared) = Evidence::of(true, || crate::say!("shared"));
            shared.note();
            shared.note();
            crate::say_once!("once");
            crate::say_once!("once");
        });
        let all = ["twice", "twice", "shared", "once"];
        assert_eq!(take_told(), all);
        begin_build();
        tell_again(&log);
        assert_eq!(take_told(), all);
        // Taken over beside other work that told the same.
        tell_again(&log);
        assert_eq!(take_told(), ["twice", "twice"]);
    }

    #[test]
    fn a_repeated_warning_is_told_once_with_its_number_of_places() {
        let _build = ONE_BUILD.lock();
        begin_build();
        let warn = |name: &str, at: u32| {
            crate::warn!(same: name.to_owned(), at: at.to_string(), "unknown '{name}' at {at}");
        };
        let count = count_warnings();
        let ((), log) = capture(|| {
            warn("window", 1);
            warn("define", 2);
            warn("window", 3);
            warn("window", 4);
        });
        // Another walk over the same source, and work that is taken over.
        warn("window", 3);
        tell_again(&log);
        crate::warn!("no loader");
        crate::warn!("no loader");
        let texts: Vec<_> = count.take().iter().map(Counted::text).collect();
        assert_eq!(
            texts,
            [
                "unknown 'window' at 1 (and 2 more places)",
                "unknown 'define' at 2",
                "no loader",
            ]
        );
        assert_eq!(take_told().len(), 11, "a record has every line");
    }

    #[test]
    fn captures_nest_and_nothing_is_noted_outside_one() {
        let missing = Path::new("/perry-reads-no-such-file");
        missing.ask_is_file();
        let (inner, outer) = capture(|| {
            missing.ask_is_dir();
            capture(|| missing.ask_exists()).1
        });
        let (inner, outer) = (files(&inner), files(&outer));
        assert_eq!((inner.len(), outer.len()), (1, 1));
        assert_eq!((inner[0].ask, outer[0].ask), (Ask::Exists, Ask::IsDir));
    }
}
