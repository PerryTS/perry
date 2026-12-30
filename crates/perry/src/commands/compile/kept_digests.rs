//! What reading a runtime archive found, kept between runs of perry.
//!
//! The archives are hundreds of megabytes and every compile needs their digest.
//! What was found stands while the file at the path has the same [`FileId`].
//! Any write through the file system gives a file another change time (`ctime`),
//! which no program can set back; a change within one tick of the clock is why
//! a file that changed in the last [`SETTLED`] is not kept.
//!
//! Not seen: a write past the file system (to the disk below it), one through a
//! memory mapping the system has not yet written back, and one made while the
//! system clock showed exactly the kept change time again.
//!
//! No answer from here is an error: whatever is wrong with the store, the file
//! is read as if there were none.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Raised when the form of the store or [`super::runtime_compat`]'s search for
/// the build stamp changes. The digest has a version of its own.
const STORE_VERSION: u32 = 1;
const VERSIONS: (u32, u32) = (
    STORE_VERSION,
    perry_gc_effects::sidecar::ARCHIVE_DIGEST_VERSION,
);
/// The newest answers; three per pair of archives in use.
const MOST: usize = 64;
/// A longer store is not one of ours: 64 answers about paths of 4 KiB.
const MOST_BYTES: u64 = 512 * 1024;
/// The coarsest clock of a trusted file system ticks once a second.
const SETTLED: Duration = Duration::from_secs(5);

/// Which file is at a path, and when it last changed, in nanoseconds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct FileId {
    device: u64,
    inode: u64,
    size: u64,
    modified: i128,
    changed: i128,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Answer {
    path: PathBuf,
    question: String,
    file: FileId,
    found: String,
}

/// `read` on the file at `path`, or what it returned for the same file when a
/// run of perry asked the same `question`.
pub(super) fn kept<E>(
    path: &Path,
    question: &str,
    read: impl FnOnce() -> Result<String, E>,
) -> Result<String, E> {
    match store_root().map(|root| root.join("archive-digests")) {
        Some(store) => kept_in(&store, SystemTime::now(), path, question, read),
        None => read(),
    }
}

/// The folder of what is kept about archives; `None` when this run keeps and
/// takes nothing.
pub(super) fn store_root() -> Option<PathBuf> {
    let unused = super::debug_facts_budget::no_cache() || super::dev_session::verify_requested();
    (!unused)
        .then(super::compressed_libs::cache_root)
        .and_then(Result::ok)
}

fn kept_in<E>(
    store: &Path,
    now: SystemTime,
    path: &Path,
    question: &str,
    read: impl FnOnce() -> Result<String, E>,
) -> Result<String, E> {
    let (Ok(path), Some(file)) = (std::path::absolute(path), file_id(path)) else {
        return read();
    };
    let same = |answer: &Answer| answer.path == path && answer.question == question;
    let known = load(store).unwrap_or_default();
    if let Some(answer) = known.into_iter().find(|a| same(a) && a.file == file) {
        return Ok(answer.found);
    }
    let found = read()?;
    if is_settled(&file, now) && file_id(&path).as_ref() == Some(&file) {
        // Two archives are read at once. Another process can still replace this
        // store with one that lacks the answer: the next run reads the file again.
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        let mut answers = load(store).unwrap_or_default();
        answers.retain(|answer| !same(answer));
        answers.truncate(MOST - 1);
        let answer = Answer {
            path: path.clone(),
            question: question.to_string(),
            file,
            found: found.clone(),
        };
        answers.insert(0, answer);
        save(store, &answers);
    }
    Ok(found)
}

/// Was the last change long enough before `now` that a later one shows?
pub(super) fn is_settled(file: &FileId, now: SystemTime) -> bool {
    let nanos = |time: Duration| time.as_nanos() as i128;
    now.duration_since(UNIX_EPOCH)
        .is_ok_and(|now| file.modified.max(file.changed) + nanos(SETTLED) < nanos(now))
}

/// `None` for a missing, damaged or older store.
fn load(store: &Path) -> Option<Vec<Answer>> {
    if std::fs::metadata(store).ok()?.len() > MOST_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(store).ok()?;
    let (digest, body) = text.split_once('\n')?;
    if digest != digest_of(body) {
        return None;
    }
    let (versions, answers) = serde_json::from_str::<((u32, u32), Vec<Answer>)>(body).ok()?;
    (versions == VERSIONS).then_some(answers)
}

fn save(store: &Path, answers: &[Answer]) {
    // A path that is not UTF-8 cannot be written down.
    let Ok(body) = serde_json::to_string(&(VERSIONS, answers)) else {
        return;
    };
    let _ = super::cache_files::write_atomic(store, format!("{}\n{body}", digest_of(&body)));
}

pub(super) fn digest_of(body: &str) -> String {
    perry_codec::hex::encode(Sha256::digest(body))
}

/// `None` where the inode or the change time cannot be relied on: a network,
/// FUSE or FAT volume makes them up, and Windows has no change time to ask for.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(super) fn file_id(path: &Path) -> Option<FileId> {
    use std::os::unix::fs::MetadataExt;
    let file = std::fs::File::open(path).ok()?;
    if !keeps_change_times(&file) {
        return None;
    }
    let meta = file.metadata().ok()?;
    let nanos = |secs: i64, nanos: i64| i128::from(secs) * 1_000_000_000 + i128::from(nanos);
    Some(FileId {
        device: meta.dev(),
        inode: meta.ino(),
        size: meta.size(),
        modified: nanos(meta.mtime(), meta.mtime_nsec()),
        changed: nanos(meta.ctime(), meta.ctime_nsec()),
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(super) fn file_id(_: &Path) -> Option<FileId> {
    None
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn keeps_change_times(file: &std::fs::File) -> bool {
    use std::os::fd::AsRawFd;
    let mut volume = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the descriptor is open and `volume` has room for the answer.
    if unsafe { libc::fstatfs(file.as_raw_fd(), volume.as_mut_ptr()) } != 0 {
        return false;
    }
    // SAFETY: the call succeeded, so it filled `volume`.
    let volume = unsafe { volume.assume_init() };
    #[cfg(target_os = "macos")]
    {
        let name = volume.f_fstypename.map(|c| c as u8);
        name.starts_with(b"apfs\0") || name.starts_with(b"hfs\0")
    }
    #[cfg(target_os = "linux")]
    {
        // ext4, XFS, Btrfs, F2FS, tmpfs, overlayfs. The type of `f_type` and of
        // the constants in `libc` differs between glibc and musl.
        const KINDS: [u64; 6] = [
            0xef53,
            0x5846_5342,
            0x9123_683e,
            0xf2f5_2010,
            0x0102_1994,
            0x794c_7630,
        ];
        KINDS.contains(&(volume.f_type as u64))
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;
    use std::convert::Infallible;

    /// A file, a store and a clock that is past [`SETTLED`].
    struct Bench {
        dir: tempfile::TempDir,
        file: PathBuf,
        later: SystemTime,
    }

    impl Bench {
        fn new() -> Self {
            let dir = tempfile::tempdir().expect("tempdir");
            let file = dir.path().join("libx.a");
            std::fs::write(&file, "one").expect("write");
            assert!(
                file_id(&file).is_some(),
                "nothing is kept on the volume of the temporary folder: set TMPDIR to another"
            );
            let later = SystemTime::now() + SETTLED * 2;
            Self { dir, file, later }
        }

        fn store(&self) -> PathBuf {
            self.dir.path().join("cache/archive-digests")
        }

        /// What `kept_in` answers at `now`, and whether it read the file.
        fn ask_at(&self, now: SystemTime) -> (String, bool) {
            let mut read = false;
            let answer = kept_in(&self.store(), now, &self.file, "text", || {
                read = true;
                Ok::<_, Infallible>(std::fs::read_to_string(&self.file).expect("read"))
            });
            (answer.unwrap(), read)
        }

        fn ask(&self) -> (String, bool) {
            self.ask_at(self.later)
        }
    }

    fn answer(text: &str, read: bool) -> (String, bool) {
        (text.to_string(), read)
    }

    #[test]
    fn a_change_that_keeps_size_and_modification_time_is_read() {
        let bench = Bench::new();
        assert_eq!(bench.ask(), answer("one", true));
        assert_eq!(bench.ask(), answer("one", false));
        let then = std::fs::metadata(&bench.file).unwrap().modified().unwrap();
        // Longer than a tick of a Linux file system's clock.
        std::thread::sleep(Duration::from_millis(30));
        std::fs::write(&bench.file, "two").unwrap();
        let file = std::fs::File::options()
            .write(true)
            .open(&bench.file)
            .unwrap();
        file.set_modified(then).unwrap();
        assert_eq!(file.metadata().unwrap().modified().unwrap(), then);
        assert_eq!(bench.ask(), answer("two", true));
        assert_eq!(bench.ask(), answer("two", false));
    }

    #[test]
    fn a_file_that_changed_just_now_is_not_kept() {
        let bench = Bench::new();
        assert_eq!(bench.ask_at(SystemTime::now()), answer("one", true));
        assert_eq!(bench.ask_at(SystemTime::now()), answer("one", true));
        assert!(!bench.store().exists());
    }

    #[test]
    fn a_file_that_changes_while_it_is_read_is_not_kept() {
        let bench = Bench::new();
        let found = kept_in(&bench.store(), bench.later, &bench.file, "text", || {
            std::fs::write(&bench.file, "longer").unwrap();
            Ok::<_, Infallible>("one".to_string())
        });
        assert_eq!(found.unwrap(), "one");
        assert!(!bench.store().exists());
        assert_eq!(bench.ask(), answer("longer", true));
    }

    #[test]
    fn a_damaged_or_older_store_is_read_over() {
        let bench = Bench::new();
        assert_eq!(bench.ask(), answer("one", true));
        let good = std::fs::read_to_string(bench.store()).unwrap();
        let body = good.split_once('\n').unwrap().1;
        let older = body.replacen(&format!("[[{STORE_VERSION},"), "[[0,", 1);
        assert_ne!(older, body);
        let damaged = [
            Vec::new(),
            vec![0xff; 40],
            good.as_bytes()[..good.len() / 2].to_vec(),
            good.replacen("one", "two", 1).into_bytes(),
            format!("{}\n{older}", digest_of(&older)).into_bytes(),
        ];
        for bytes in damaged {
            std::fs::write(bench.store(), &bytes).unwrap();
            assert_eq!(bench.ask(), answer("one", true), "{bytes:?}");
            assert_eq!(bench.ask(), answer("one", false));
        }
        // A store that cannot be written: a directory is in its place.
        std::fs::remove_file(bench.store()).unwrap();
        std::fs::create_dir(bench.store()).unwrap();
        assert_eq!(bench.ask(), answer("one", true));
    }

    #[test]
    fn the_store_holds_the_newest_answers() {
        let bench = Bench::new();
        for question in 0..MOST + 10 {
            let read = || Ok::<_, Infallible>(String::new());
            let question = question.to_string();
            kept_in(&bench.store(), bench.later, &bench.file, &question, read).unwrap();
        }
        let answers = load(&bench.store()).expect("store");
        assert_eq!(answers.len(), MOST);
        assert_eq!(answers[0].question, (MOST + 9).to_string());
    }

    /// Processes that write at once leave a whole store at every moment.
    #[test]
    fn processes_that_write_at_once_leave_a_whole_store() {
        const DIR: &str = "KEPT_DIGESTS_TEST_DIR";
        if let Some(dir) = std::env::var_os(DIR) {
            let dir = PathBuf::from(dir);
            for i in 0..200 {
                // Answers of many lengths, so that a torn write shows.
                let found = "x".repeat(i * 37 % 4000);
                let question = format!("{} {}", std::process::id(), i % 40);
                let later = SystemTime::now() + SETTLED * 2;
                let read = || Ok::<_, Infallible>(found.clone());
                kept_in(
                    &dir.join("store"),
                    later,
                    &dir.join("libx.a"),
                    &question,
                    read,
                )
                .unwrap();
            }
            return;
        }
        let bench = Bench::new();
        let writer = || {
            std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "--test-threads=1"])
                .arg(concat!(
                    "commands::compile::kept_digests::tests::",
                    "processes_that_write_at_once_leave_a_whole_store"
                ))
                .env(DIR, bench.dir.path())
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap()
        };
        let mut writers = [writer(), writer()];
        let store = bench.dir.path().join("store");
        let mut whole = 0;
        while writers.iter_mut().any(|w| w.try_wait().unwrap().is_none()) {
            if store.exists() {
                assert!(load(&store).is_some(), "a reader saw a partial store");
                whole += 1;
            }
        }
        for mut writer in writers {
            assert!(writer.wait().unwrap().success());
        }
        assert!(whole > 0);
    }
}
