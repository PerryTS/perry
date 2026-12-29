//! `PERRY_CONTAINER_VERIFY_IMAGES` with a stub `cosign` that accepts `good:*`.
//! One test: the setting and `PATH` belong to the whole process.
#![cfg(unix)]

mod common;

use common::MockBackend;
use perry_container_compose::compose::ComposeEngine;
use perry_container_compose::types::ComposeSpec;
use perry_container_compose::verification::{check_build, check_container, checked_image};
use perry_container_compose::{RunGraphOptions, WorkloadGraph, WorkloadGraphEngine, rt};
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

const PINNED: &str =
    "good:1@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn set(value: &str) {
    // SAFETY: the only test of this process, and nothing else runs yet.
    unsafe { std::env::set_var("PERRY_CONTAINER_VERIFY_IMAGES", value) };
}

fn engine(backend: &MockBackend, services: serde_json::Value) -> Arc<ComposeEngine> {
    let spec = serde_json::json!({ "services": services, "networks": { "n": {} } });
    let spec: ComposeSpec = serde_json::from_value(spec).unwrap();
    Arc::new(ComposeEngine::new(
        spec,
        "p".into(),
        Arc::new(backend.clone()),
    ))
}

fn up(backend: &MockBackend, services: serde_json::Value) -> Result<(), String> {
    rt::block_on(engine(backend, services).up(&[], true, false, false))
        .map(drop)
        .map_err(|e| e.to_string())
}

fn run_graph(backend: &MockBackend, image: &str) -> Result<(), String> {
    let node = |id: &str, image: &str| {
        serde_json::json!({ "id": id, "name": id, "image": image, "ports": [], "env": {},
            "dependsOn": if id == "b" { vec!["a"] } else { vec![] }, "depends_on": [] })
    };
    let graph: WorkloadGraph = serde_json::from_value(serde_json::json!({
        "name": "g", "edges": [], "nodes": { "a": node("a", "good:1"), "b": node("b", image) }
    }))
    .unwrap();
    let options: RunGraphOptions =
        serde_json::from_str(r#"{"strategy":"sequential","onFailure":"rollbackAll"}"#).unwrap();
    rt::block_on(WorkloadGraphEngine::new(graph, Arc::new(backend.clone())).run(options))
        .map(drop)
        .map_err(|e| e.to_string())
}

fn images(backend: &MockBackend) -> Vec<String> {
    let state = backend.state.lock().unwrap();
    state.containers.values().map(|c| c.image.clone()).collect()
}

fn untouched(backend: &MockBackend) -> bool {
    let state = backend.state.lock().unwrap();
    state.actions.is_empty() && state.containers.is_empty()
}

#[test]
fn a_demanded_check_covers_every_image() {
    let bin = std::env::temp_dir().join(format!("perry-stub-cosign-{}", std::process::id()));
    std::fs::create_dir_all(&bin).unwrap();
    let digest = &PINNED[PINNED.find('@').unwrap() + 1..];
    let stub = format!(
        "#!/bin/sh\nfor image; do :; done\ncase \"$image\" in good:*) \
         echo '[{{\"critical\":{{\"image\":{{\"docker-manifest-digest\":\"{digest}\"}}}}}}]';; \
         *) echo 'no signatures found' >&2; exit 1;; esac\n"
    );
    std::fs::write(bin.join("cosign"), stub).unwrap();
    std::fs::set_permissions(bin.join("cosign"), PermissionsExt::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    // SAFETY: as in `set`.
    unsafe { std::env::set_var("PATH", path) };

    let good = serde_json::json!({ "image": "good:1", "container_name": "c" });
    let bad = serde_json::json!({ "image": "bad:1" });
    let built = serde_json::json!({ "build": { "context": "." } });

    // Off: nothing is checked, and the tag is used as it is.
    let old = MockBackend::default();
    up(&old, serde_json::json!({ "a": good, "b": bad })).unwrap();
    run_graph(&old, "bad:1").unwrap();
    check_build("mine").unwrap();
    rt::block_on(check_container(&old, "c")).unwrap();

    // Of a stack where only `b` was created by a tag.
    let mixed = MockBackend::default();
    let stack = engine(
        &mixed,
        serde_json::json!({
            "a": { "image": PINNED, "container_name": "a" },
            "b": { "image": "bad:1", "container_name": "b" },
        }),
    );
    rt::block_on(stack.clone().up(&[], true, false, false)).unwrap();

    rt::block_on(stack.stop(&[])).unwrap();
    let running = |b: &MockBackend| {
        let state = b.state.lock().unwrap();
        let statuses = state.containers.values().map(|c| c.status.as_str());
        statuses.filter(|s| *s == "running").count()
    };

    for on in ["1", "true"] {
        set(on);
        let before = mixed.state.lock().unwrap().actions.len();
        assert!(rt::block_on(stack.start(&[])).is_err());
        assert!(rt::block_on(stack.restart(&[])).is_err());
        let after = mixed.state.lock().unwrap().actions.len();
        assert_eq!((after, running(&mixed)), (before, 0), "a refused stack");

        let backend = MockBackend::default();
        for services in [
            serde_json::json!({ "a": good, "b": bad }),
            serde_json::json!({ "a": good, "b": built }),
            serde_json::json!({ "a": good, "b": {} }),
        ] {
            let error = up(&backend, services).unwrap_err();
            assert!(error.contains("verification failed"), "{error}");
        }
        let error = run_graph(&backend, "bad:1").unwrap_err();
        assert!(error.contains("no signatures found"), "{error}");
        assert!(untouched(&backend), "a refused stack starts nothing");
        assert!(check_build("mine").is_err());

        up(&backend, serde_json::json!({ "a": good })).unwrap();
        run_graph(&backend, "good:1").unwrap();
        assert_eq!(images(&backend), [PINNED; 3]);
        assert_eq!(rt::block_on(checked_image(PINNED)).unwrap(), PINNED);
        rt::block_on(check_container(&backend, "c")).unwrap();
    }

    // A container from before the check is not started, and `up` replaces it.
    assert!(rt::block_on(check_container(&old, "c")).is_err());
    up(&old, serde_json::json!({ "a": good })).unwrap();
    assert_eq!(old.state.lock().unwrap().containers["c"].image, PINNED);

    // A word it does not know is an error, also for a good image.
    for unknown in ["warn", "enforced"] {
        set(unknown);
        let backend = MockBackend::default();
        let error = up(&backend, serde_json::json!({ "a": good })).unwrap_err();
        assert!(error.contains(unknown), "{error}");
        assert!(run_graph(&backend, "good:1").is_err());
        assert!(untouched(&backend));
    }
    std::fs::remove_dir_all(&bin).unwrap();
}
