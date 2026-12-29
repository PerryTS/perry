//! Path identities for the generated CommonJS registry operations.

use crate::r#gen::Gen;
use crate::model::*;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// The canonical spelling of a path, and whether it is a directory.
pub(crate) type OnDisk = (String, bool);

/// Every path the analysis asked the disk about. A kept result holds them and
/// is valid only while the disk gives the same answers (`stored.rs`).
static ASKED: Mutex<BTreeMap<String, OnDisk>> = Mutex::new(BTreeMap::new());

/// What the disk says about `path` in this build.
pub(crate) fn on_disk(path: &str) -> OnDisk {
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    asked
        .entry(path.to_owned())
        .or_insert_with(|| look(path))
        .clone()
}

pub(crate) fn asked() -> BTreeMap<String, OnDisk> {
    ASKED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Take the answers of a kept result over; `false` when the disk gives another.
pub(crate) fn take_asked(answers: BTreeMap<String, OnDisk>) -> bool {
    let same = answers.iter().all(|(path, answer)| look(path) == *answer);
    if same {
        let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
        asked.extend(answers);
    }
    same
}

fn look(path: &str) -> OnDisk {
    let canonical = std::fs::canonicalize(path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string());
    (canonical, std::path::Path::new(path).is_dir())
}

impl<'a> Gen<'a> {
    pub(crate) fn cjs_path_node(&mut self, path: &str) -> NodeId {
        // Generated wrappers pass canonical absolute filenames. Canonicalize
        // existing aliases exactly as the runtime registry does; absent paths
        // keep their spelling and are conservatively nullable on lookup.
        let (key, _) = on_disk(path);
        if let Some(&node) = self.cjs_paths.get(&key) {
            return node;
        }
        let node = self.m.node_named("cjs-path", || format!("cjs-path({key})"));
        let spelled = self.m.atom(path);
        let canon = self.m.atom(&key);
        self.m.cjs_paths.insert(spelled, node);
        self.m.cjs_paths.insert(canon, node);
        self.cjs_paths.insert(key, node);
        node
    }
}
