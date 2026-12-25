use super::*;

fn directory() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "perry-unit-cache-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&path).unwrap();
    path
}

fn store_in(directory: &Path) -> UnitStore {
    UnitStore::with_policy(directory.to_path_buf(), "compiler".into(), false, true)
}

fn entry(store: &UnitStore, ir: &str) -> UnitEntry {
    let mut key = store.key("x86_64-unknown-linux-gnu", ["-c", "-O3"], true);
    key.field(ir.as_bytes());
    store.entry(key)
}

#[test]
fn a_finished_unit_is_found_by_its_input_alone() {
    let dir = directory();
    let first = store_in(&dir);
    assert!(entry(&first, "ir").reuse().is_none());
    entry(&first, "ir").publish("1/3", b"object").unwrap();
    // Another build, another module, another position in it.
    let second = store_in(&dir).for_module("other");
    assert_eq!(entry(&second, "ir").reuse().unwrap(), b"object");
    assert!(entry(&second, "other ir").reuse().is_none());
    assert_eq!((first.counts(), second.counts()), ((0, 1), (1, 0)));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn everything_that_decides_the_object_is_in_the_key() {
    let dir = directory();
    let name = |identity: &str, target: &str, args: &[&str], roots: bool, ir: &[&str]| {
        let store = UnitStore::with_policy(dir.clone(), identity.into(), false, true);
        let mut key = store.key(target, args.iter().copied(), roots);
        for field in ir {
            key.field(field.as_bytes());
        }
        store.entry(key).path
    };
    let names = [
        name("a", "t", &["-c", "-O3"], true, &["x"]),
        name("b", "t", &["-c", "-O3"], true, &["x"]),
        name("a", "u", &["-c", "-O3"], true, &["x"]),
        name("a", "t", &["-S", "-O3"], true, &["x"]),
        name("a", "t", &["-c", "-O0"], true, &["x"]),
        name("a", "t", &["-c", "-O3", "-march=native"], true, &["x"]),
        name("a", "t", &["-c-O3"], true, &["x"]),
        name("a", "t", &["-c", "-O3"], false, &["x"]),
        name("a", "t", &["-c", "-O3"], true, &["y"]),
        name("a", "t", &["-c", "-O3"], true, &["x", ""]),
        name("a", "t", &["-c"], true, &["-O3", "x"]),
    ];
    let unique: std::collections::BTreeSet<_> = names.iter().collect();
    assert_eq!(unique.len(), names.len());
    assert_eq!(names[0], name("a", "t", &["-c", "-O3"], true, &["x"]));
    std::fs::remove_dir_all(dir).unwrap();
}

/// The driver sets `program_*` state for a whole compile. What the backend
/// reads of it decides object bytes without appearing in the IR, so `key` must
/// hash it. (Environment switches come in through the driver's identity.)
#[test]
fn program_state_the_backend_reads_is_in_the_key() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![source.join("inprocess.rs"), source.join("gc_map.rs")];
    let mut directories = vec![source.join("inprocess"), source.join("dialect")];
    while let Some(directory) = directories.pop() {
        for file in std::fs::read_dir(directory).unwrap() {
            let path = file.unwrap().path();
            if path.is_dir() {
                directories.push(path);
            } else if !path.to_string_lossy().contains("test") {
                files.push(path);
            }
        }
    }
    let mut read = std::collections::BTreeSet::new();
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        for (at, _) in text.match_indices("::program_") {
            let name: String = text[at + 2..]
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            read.insert(name);
        }
    }
    assert!(read.contains("program_function_layout"), "{read:?}");
    let keyed = include_str!("../unit_cache.rs");
    for name in read {
        assert!(
            keyed.contains(&format!("::{name}()")) || keyed.contains(&format!("::{name}_key()")),
            "the backend reads {name}, which UnitStore::key does not hash"
        );
    }
}

#[test]
fn corrupt_or_truncated_entries_are_misses() {
    let dir = directory();
    let store = store_in(&dir);
    let entry = entry(&store, "ir");
    entry.publish("1/1", b"finished object").unwrap();
    let original = std::fs::read(&entry.path).unwrap();
    for length in 0..original.len() {
        std::fs::write(&entry.path, &original[..length]).unwrap();
        assert!(entry.reuse().is_none());
    }
    let mut corrupt = original;
    corrupt[HEADER] ^= 1;
    std::fs::write(&entry.path, corrupt).unwrap();
    assert!(entry.reuse().is_none());
    entry.publish("1/1", b"recompiled object").unwrap();
    assert_eq!(entry.reuse().unwrap(), b"recompiled object");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn check_mode_compiles_anyway_and_reports_another_object() {
    let dir = directory();
    entry(&store_in(&dir), "ir")
        .publish("1/1", b"object")
        .unwrap();
    let checking = UnitStore::with_policy(dir.clone(), "compiler".into(), true, false)
        .for_module("src/main.ts");
    let checked = entry(&checking, "ir");
    assert!(checked.reuse().is_none());
    checked.publish("1/1", b"object").unwrap();
    let error = checked.publish("2/7", b"obJect").unwrap_err().to_string();
    assert!(error.contains("src/main.ts, unit 2/7"), "{error}");
    assert!(error.contains("first difference at 2"), "{error}");
    // The stored object stays: it is one side of the comparison.
    assert_eq!(checked.load().unwrap(), b"object");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_size_bound_can_be_set() {
    assert_eq!(max_store_bytes(None), 2 << 30);
    assert_eq!(max_store_bytes(Some("512")), 512 << 20);
    assert_eq!(max_store_bytes(Some("lots")), 2 << 30);
}

#[test]
fn trimming_drops_the_least_recently_used_entries() {
    let dir = directory();
    let store = store_in(&dir);
    let object = [7u8; 1000];
    let entries: Vec<_> = (0..4).map(|i| entry(&store, &i.to_string())).collect();
    for (i, entry) in entries.iter().enumerate() {
        entry.publish("1/1", &object).unwrap();
        let age = std::time::Duration::from_secs(1000 - i as u64);
        std::fs::File::options()
            .write(true)
            .open(&entry.path)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - age)
            .unwrap();
    }
    // Reuse makes the oldest entry the newest.
    assert!(entries[0].reuse().is_some());
    trim_directory(&dir, 5000);
    assert!(entries.iter().all(|entry| entry.load().is_some()));
    trim_directory(&dir, 4000);
    let kept: Vec<_> = entries.iter().map(|e| e.load().is_some()).collect();
    assert_eq!(kept, [true, false, false, true]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scope_is_nested_disabled_and_thread_local() {
    let dir = directory();
    let here = || current().map(|store| store.shared.directory.clone());
    assert!(here().is_none());
    {
        let _outer = enter(Some(store_in(&dir)));
        assert_eq!(here().as_ref(), Some(&dir));
        {
            let _inner = enter(None);
            assert!(here().is_none());
        }
        assert_eq!(here().as_ref(), Some(&dir));
        std::thread::spawn(|| assert!(current().is_none()))
            .join()
            .unwrap();
    }
    assert!(here().is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_unwritable_store_is_nonfatal() {
    let dir = directory();
    let path = dir.join("not-a-directory");
    std::fs::write(&path, b"file").unwrap();
    let store = store_in(&path);
    let unusable = entry(&store, "ir");
    unusable.publish("1/1", b"object").unwrap();
    assert!(unusable.reuse().is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

/// Both transports: the second compile of a unit does not run LLVM and
/// returns the same bytes.
#[cfg(feature = "llvm-inprocess")]
#[test]
fn the_text_transport_reuses_an_identical_unit() {
    let dir = directory();
    let ir = "define double @unit_cache_probe(double %a) {\n  %r = fadd double %a, 1.0\n  ret double %r\n}\n";
    let compile = |text: &str| crate::linker::compile_ll_to_object(text, None).unwrap();
    let plain = compile(ir);
    let store = store_in(&dir);
    let _scope = enter(Some(store.clone()));
    assert_eq!(compile(ir), plain);
    assert_eq!(compile(ir), plain);
    assert_eq!(store.counts(), (1, 1));
    compile(&ir.replace("1.0", "2.0"));
    assert_eq!(store.counts(), (1, 2));
    std::fs::remove_dir_all(dir).unwrap();
}
