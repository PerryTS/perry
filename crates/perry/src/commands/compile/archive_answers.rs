//! What the link stage found in the runtime archives, kept between runs of
//! perry beside the digests, by the rules of [`super::kept_digests`].
//!
//! Each question about a list of archives has one file. It names the question,
//! the compiler, the archives and which file was at each path. A file that
//! differs in any of these, or whose digest is wrong, is as good as none.

use super::kept_digests::{FileId, digest_of, file_id, is_settled, store_root};
use serde::{Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The newest answers stay: a link with every extension asks about 40 archives.
const MOST: usize = 256;
/// A longer file is not one of ours.
const MOST_BYTES: u64 = 4 * 1024 * 1024;

pub(super) struct Question<'a> {
    pub(super) name: &'a str,
    /// Raised when the type of the answer or its meaning changes.
    pub(super) version: u32,
    /// Everything but the archives and the compiler that the answer depends on.
    pub(super) given: String,
    pub(super) archives: &'a [PathBuf],
}

/// The answer of `read`, or the one it gave an earlier run of this compiler for
/// the same archives. `read` also says whether it could read all of them: an
/// answer that lacks something is not kept.
pub(super) fn kept<T: Serialize + DeserializeOwned>(
    question: &Question<'_>,
    read: impl FnOnce() -> (T, bool),
) -> T {
    match (store_root(), super::object_cache::linker_build_id()) {
        (Some(root), Some(perry)) => {
            let store = root.join("archive-answers");
            kept_in(&store, SystemTime::now(), &perry, question, read)
        }
        _ => read().0,
    }
}

fn kept_in<T: Serialize + DeserializeOwned>(
    store: &Path,
    now: SystemTime,
    perry: &str,
    question: &Question<'_>,
    read: impl FnOnce() -> (T, bool),
) -> T {
    let Some((path, head, files)) = place(store, perry, question) else {
        return read().0;
    };
    if let Some(found) = load(&path, &head) {
        return found;
    }
    let (found, whole) = read();
    if whole
        && files.iter().all(|file| is_settled(file, now))
        && file_ids(question.archives).as_ref() == Some(&files)
        && let Ok(body) = serde_json::to_string(&found)
    {
        let text = format!("{head}\n{body}");
        let _ = super::cache_files::write_atomic(&path, format!("{}\n{text}", digest_of(&text)));
        drop_oldest(store);
    }
    found
}

/// Where the answer is, the first line it must have, and the files at the paths.
fn place(
    store: &Path,
    perry: &str,
    question: &Question<'_>,
) -> Option<(PathBuf, String, Vec<FileId>)> {
    let Question {
        name,
        version,
        given,
        archives,
    } = question;
    let paths: Option<Vec<PathBuf>> = archives
        .iter()
        .map(|path| std::path::absolute(path).ok())
        .collect();
    let paths = paths?;
    let files = file_ids(archives)?;
    // A path that is not UTF-8 cannot be written down.
    let slot = digest_of(&serde_json::to_string(&(name, &paths)).ok()?);
    let head = serde_json::to_string(&(name, version, perry, given, &paths, &files)).ok()?;
    Some((store.join(slot), head, files))
}

fn file_ids(paths: &[PathBuf]) -> Option<Vec<FileId>> {
    paths.iter().map(|path| file_id(path)).collect()
}

fn load<T: DeserializeOwned>(path: &Path, head: &str) -> Option<T> {
    if std::fs::metadata(path).ok()?.len() > MOST_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let (digest, text) = text.split_once('\n')?;
    let body = text.strip_prefix(head)?.strip_prefix('\n')?;
    if digest != digest_of(text) {
        return None;
    }
    serde_json::from_str(body).ok()
}

fn drop_oldest(store: &Path) {
    let Ok(entries) = std::fs::read_dir(store) else {
        return;
    };
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    let Some(surplus) = files.len().checked_sub(MOST).filter(|n| *n > 0) else {
        return;
    };
    files.sort();
    for (_, path) in &files[..surplus] {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Two archives, a store and a clock that is past `kept_digests::SETTLED`.
    struct Bench {
        dir: tempfile::TempDir,
        archives: [PathBuf; 2],
        later: SystemTime,
    }

    impl Bench {
        fn new() -> Self {
            let dir = tempfile::tempdir().expect("tempdir");
            let archives = ["a.a", "b.a"].map(|name| dir.path().join(name));
            for path in &archives {
                std::fs::write(path, "one").unwrap();
            }
            assert!(
                file_ids(&archives).is_some(),
                "nothing is kept on the volume of the temporary folder: set TMPDIR to another"
            );
            let later = SystemTime::now() + Duration::from_secs(10);
            Self {
                dir,
                archives,
                later,
            }
        }

        fn store(&self) -> PathBuf {
            self.dir.path().join("cache/archive-answers")
        }

        fn question(&self) -> Question<'_> {
            Question {
                name: "text",
                version: 1,
                given: String::new(),
                archives: &self.archives,
            }
        }

        /// Whether `question` had to read the archives.
        fn reads(&self, perry: &str, question: &Question<'_>) -> bool {
            let mut read = false;
            let text = |path: &PathBuf| std::fs::read_to_string(path).unwrap();
            let now: Vec<String> = question.archives.iter().map(text).collect();
            let found = kept_in(&self.store(), self.later, perry, question, || {
                read = true;
                (now.clone(), true)
            });
            assert_eq!(found, now);
            read
        }

        fn only_file(&self) -> PathBuf {
            let mut files = std::fs::read_dir(self.store()).unwrap();
            let file = files.next().unwrap().unwrap().path();
            assert!(files.next().is_none());
            file
        }
    }

    #[test]
    fn an_answer_is_of_one_question_compiler_and_list_of_files() {
        let bench = Bench::new();
        let q = || bench.question();
        assert!(bench.reads("p", &q()));
        assert!(!bench.reads("p", &q()));
        assert!(bench.reads("other perry", &q()));
        assert!(bench.reads("p", &q()));
        assert!(bench.reads("p", &Question { version: 2, ..q() }));
        assert!(bench.reads("p", &q()));
        let given = "x".to_string();
        assert!(bench.reads("p", &Question { given, ..q() }));
        assert!(bench.reads("p", &q()));
        let name = "other";
        assert!(bench.reads("p", &Question { name, ..q() }));
        let [a, b] = bench.archives.clone();
        for archives in [[b.clone(), a.clone()].as_slice(), &[a]] {
            assert!(bench.reads("p", &Question { archives, ..q() }));
        }
        assert!(!bench.reads("p", &q()));
        // The second archive, with the same size.
        std::thread::sleep(Duration::from_millis(30));
        std::fs::write(&b, "two").unwrap();
        assert!(bench.reads("p", &q()));
        assert!(!bench.reads("p", &q()));
    }

    #[test]
    fn a_damaged_answer_is_read_over() {
        let bench = Bench::new();
        assert!(bench.reads("p", &bench.question()));
        let file = bench.only_file();
        let good = std::fs::read_to_string(&file).unwrap();
        let text = good.split_once('\n').unwrap().1;
        let (head, _) = text.split_once('\n').unwrap();
        let shape = format!("{head}\n{{}}");
        let damaged = [
            Vec::new(),
            vec![0xff; 40],
            good.as_bytes()[..good.len() - 3].to_vec(),
            good.replacen("one", "two", 1).into_bytes(),
            format!("{}\n{shape}", digest_of(&shape)).into_bytes(),
        ];
        for bytes in damaged {
            std::fs::write(&file, &bytes).unwrap();
            assert!(bench.reads("p", &bench.question()), "{bytes:?}");
            assert!(!bench.reads("p", &bench.question()));
        }
    }

    #[test]
    fn an_answer_that_may_be_wrong_later_is_not_kept() {
        let bench = Bench::new();
        let ask = |now, read: &dyn Fn() -> (u32, bool)| {
            kept_in(&bench.store(), now, "p", &bench.question(), read);
            assert!(!bench.store().exists());
        };
        ask(bench.later, &|| (1, false));
        ask(SystemTime::now(), &|| (1, true));
        ask(bench.later, &|| {
            std::fs::write(&bench.archives[1], "longer").unwrap();
            (1, true)
        });
    }

    #[test]
    fn the_store_holds_the_newest_answers() {
        let bench = Bench::new();
        std::fs::create_dir_all(bench.store()).unwrap();
        for i in 0..MOST + 3 {
            let file = std::fs::File::create(bench.store().join(i.to_string())).unwrap();
            let age = Duration::from_secs((MOST + 10 - i) as u64);
            file.set_modified(SystemTime::now() - age).unwrap();
        }
        assert!(bench.reads("p", &bench.question()));
        assert!(!bench.reads("p", &bench.question()));
        assert_eq!(std::fs::read_dir(bench.store()).unwrap().count(), MOST);
        assert!(!bench.store().join("3").exists() && bench.store().join("4").exists());
    }
}
