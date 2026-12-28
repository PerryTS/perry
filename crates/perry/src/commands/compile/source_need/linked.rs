//! An input section is a module's indivisible, byte-aligned pair of pools.
//! Section GC can omit it even when other sections of that object survive.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use object::{Object, ObjectSection};
use perry_codegen::codegen::source_need::StoredModule;

pub(super) fn section(bytes: &[u8]) -> Result<Vec<u8>> {
    let object = object::File::parse(bytes)?;
    let mut data = Vec::new();
    for section in object.sections() {
        let name = section.name()?;
        if matches!(name, ".perry_src" | "__perry_src") || name.ends_with("$perry_src") {
            data.extend_from_slice(section.data()?);
        }
    }
    Ok(data)
}

// The linker concatenates live input sections in object order. Keep all
// reachable output offsets: a discarded input can be a prefix of a live one.
// Each offset needs just one predecessor. For identical copies the earliest
// complete match gets the charge, once per copy actually present.
fn survivors<'a>(inputs: &'a [(String, Vec<u8>)], linked: &[u8]) -> Result<BTreeSet<&'a str>> {
    let mut paths = Vec::new();
    let mut ends = BTreeMap::from([(0usize, None::<usize>)]);
    let mut remaining: usize = inputs.iter().map(|(_, bytes)| bytes.len()).sum();
    for (prefix, bytes) in inputs {
        remaining -= bytes.len();
        if bytes.is_empty() {
            continue;
        }
        let next: Vec<_> = ends
            .iter()
            .filter_map(|(&offset, &path)| {
                linked[offset..]
                    .starts_with(bytes)
                    .then_some((offset + bytes.len(), path))
            })
            .collect();
        for (end, path) in next {
            ends.entry(end).or_insert_with(|| {
                paths.push((prefix.as_str(), path));
                Some(paths.len() - 1)
            });
        }
        ends.retain(|&offset, _| linked.len() - offset <= remaining);
    }
    let mut live = BTreeSet::new();
    let mut cursor = *ends
        .get(&linked.len())
        .context("linked .perry_src does not match the input sections")?;
    while let Some(i) = cursor {
        let (prefix, previous) = paths[i];
        live.insert(prefix);
        cursor = previous;
    }
    Ok(live)
}

pub(super) fn reconcile(
    stored: &mut BTreeMap<String, StoredModule>,
    inputs: &[(String, Vec<u8>)],
    linked: &[u8],
) -> Result<()> {
    let live = survivors(inputs, linked)?;
    for (prefix, data) in inputs {
        if live.contains(prefix.as_str()) {
            let m = stored
                .get(prefix)
                .context("linked source has no recorded module")?;
            ensure!(
                m.physical_len == data.len(),
                "{prefix}: {} recorded bytes, {} in input section",
                m.physical_len,
                data.len()
            );
        }
    }
    stored.retain(|prefix, _| live.contains(prefix.as_str()));
    let physical: usize = stored.values().map(|m| m.physical_len).sum();
    ensure!(
        physical == linked.len(),
        "recorded pools ({physical} B) differ from linked .perry_src ({} B)",
        linked.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn section_gc_drops_one_of_two_modules() {
        use std::{fs, process::Command};
        let tmp = tempfile::tempdir().unwrap();
        let mut stored = BTreeMap::new();
        let mut inputs = Vec::new();
        for (name, body) in [
            ("dead", "const char dead[] = \"lost\";"),
            (
                "live",
                "const char live[] = \"kept\"; int main(int i, char **v) { return live[i & 3]; }",
            ),
        ] {
            fs::write(
                tmp.path().join("input.c"),
                format!("__attribute__((section(\".perry_src\"), aligned(1))) {body}"),
            )
            .unwrap();
            let obj = format!("{name}.o");
            assert!(
                Command::new("cc")
                    .current_dir(tmp.path())
                    .args(["-O0", "-c", "input.c", "-o", &obj])
                    .status()
                    .unwrap()
                    .success()
            );
            let bytes = section(&fs::read(tmp.path().join(obj)).unwrap()).unwrap();
            assert_eq!(bytes.len(), 5);
            stored.insert(
                name.to_string(),
                StoredModule {
                    physical_len: bytes.len(),
                    blob_len: 20,
                    ..Default::default()
                },
            );
            inputs.push((name.to_string(), bytes));
        }
        assert!(
            Command::new("cc")
                .current_dir(tmp.path())
                .args(["dead.o", "live.o", "-Wl,--gc-sections", "-o", "out"])
                .status()
                .unwrap()
                .success()
        );
        let linked = section(&fs::read(tmp.path().join("out")).unwrap()).unwrap();
        assert_eq!(linked, b"kept\0");
        reconcile(&mut stored, &inputs, &linked).unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored["live"].blob_len, 20);
        assert_eq!(
            stored.values().map(|m| m.physical_len).sum::<usize>(),
            linked.len()
        );
    }

    #[test]
    fn complete_inputs_only_and_one_charge_per_linked_copy() {
        let inputs = [
            ("short".into(), b"a".to_vec()),
            ("long".into(), b"ab".to_vec()),
            ("copy".into(), b"ab".to_vec()),
        ];
        assert_eq!(survivors(&inputs, b"ab").unwrap(), BTreeSet::from(["long"]));
        assert_eq!(
            survivors(&inputs, b"abab").unwrap(),
            BTreeSet::from(["long", "copy"])
        );
        assert!(survivors(&inputs, b"").unwrap().is_empty());
        assert!(survivors(&inputs, b"ababab").is_err());
    }

    #[test]
    fn accounting_rejects_bad_recorded_lengths() {
        let mut stored = BTreeMap::from([(
            "one".into(),
            StoredModule {
                physical_len: 2,
                ..Default::default()
            },
        )]);
        assert!(reconcile(&mut stored, &[("one".into(), vec![1])], &[1]).is_err());
    }
}
