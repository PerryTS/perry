//! `RUNTIME_ENTRIES` classifies exactly the runtime entries that `perry-ffi`
//! declares.
use perry_api_manifest::{runtime_reach, RUNTIME_ENTRIES};
use std::collections::BTreeSet;

fn declared() -> BTreeSet<String> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../perry-ffi/src");
    let mut out = BTreeSet::new();
    for entry in std::fs::read_dir(dir).expect("perry-ffi sources") {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        for line in text.lines().filter(|l| !l.trim_start().starts_with("//")) {
            for (at, _) in line.match_indices("fn ") {
                if at > 0 && line.as_bytes()[at - 1].is_ascii_alphanumeric() {
                    continue;
                }
                let name: String = line[at + 3..]
                    .chars()
                    .take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_')
                    .collect();
                if name.starts_with("js_") || name.starts_with("perry_") {
                    out.insert(name);
                }
            }
        }
    }
    out
}

#[test]
fn every_declared_runtime_entry_is_classified() {
    let declared = declared();
    assert!(declared.len() > 100, "the scan found the declarations");
    for name in &declared {
        assert!(runtime_reach(name).is_some(), "{name} is not classified");
    }
    for (name, _) in RUNTIME_ENTRIES {
        assert!(
            declared.contains(*name),
            "{name} is not declared by perry-ffi"
        );
    }
    assert!(
        RUNTIME_ENTRIES.windows(2).all(|w| w[0].0 < w[1].0),
        "sorted"
    );
}
