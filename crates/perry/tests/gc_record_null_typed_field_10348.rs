//! #10348 — a closed-shape record field minted from a `null`-typed local is
//! left OUT of the class's compile-time GC pointer mask, so the collector
//! never scans that slot.
//!
//! `var head = null` infers `Type::Null`; the loop below then stores an object
//! into it. `typed_shape::type_is_pointer_bearing` answers `false` for
//! `Type::Null`, so the `next` slot of the synthesized `__AnonShape_*` record
//! was excluded from the mask that `js_gc_typed_shape_id_for_keys` registers
//! (#8405). Every allocation stamps `SIDE_MASK | TYPED_LAYOUT_INTACT` from the
//! baked header image, which means no per-object validation and no downgrade:
//! the chain hanging off `next` was neither marked nor rewritten, and the
//! program printed a truncated, cross-linked graph with exit code 0.
//!
//! **Output parity alone is not the check.** In a plain run the dropped
//! children may not be recycled into anything visible yet, and the program
//! prints the right count from a corrupt heap. The run is a GC stress run
//! (`support/gc_stress.rs`): a dropped child is freed and poisoned, so the walk
//! over the chains reads poison.

#[path = "support/gc_stress.rs"]
mod gc_stress;

use std::path::PathBuf;
use std::process::Command;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

/// A ring of retained 8-node chains, each node carrying a heap-pointer field
/// allocated with it (`payload`) and a later heap-pointer store (`tag`).
const RETAINED_CHAIN_RING: &str = r#"
var CHAINS = 2000, CHAIN_LEN = 8, TOTAL = 20000;

function makeChain(seed) {
  var head = null;
  for (var i = 0; i < CHAIN_LEN; i++) {
    head = { id: seed + i, payload: [seed, i], tag: null, next: head };
  }
  return head;
}

var ring = new Array(CHAINS);
for (var i = 0; i < CHAINS; i++) ring[i] = null;

for (var n = 0; n < TOTAL; n++) {
  var c = makeChain(n);
  c.tag = "n" + (n % 64);
  ring[n % CHAINS] = c;
}

var nodes = 0, truncated = 0;
for (var i = 0; i < CHAINS; i++) {
  var cur = ring[i], d = 0;
  while (cur !== null) { nodes++; cur = cur.next; d++; if (d > 50) break; }
  if (d !== CHAIN_LEN) truncated++;
}
console.log("nodes=" + nodes + " expected=" + (CHAINS * CHAIN_LEN) + " truncated=" + truncated);
"#;

#[test]
fn retained_chain_ring_keeps_every_next_edge_scannable() {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("main.ts");
    let output = dir.path().join("main_bin");
    std::fs::write(&entry, RETAINED_CHAIN_RING).expect("write entry");

    let compile = Command::new(perry_bin())
        .current_dir(dir.path())
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&output)
        .arg("--no-cache")
        // The from-space scan below is a `gc-instruments` knob. Since
        // bfd3465fb a binary built without the instruments refuses it at
        // startup, so link them in on the COMPILE step (#11560).
        .env("PERRY_GC_INSTRUMENTS", "1")
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );

    // A field the class's pointer mask leaves out is not traced: what only it names is freed at
    // the next birth, and the walk over the chains reads poisoned memory.
    let run = Command::new(&output)
        .current_dir(dir.path())
        .envs(gc_stress::ENV)
        .output()
        .expect("run compiled binary");
    assert!(
        run.status.success(),
        "the stress run lost an object (exit {:?}) — a record field \
         typed from a `null`-initialized local was left out of the class's GC \
         pointer mask (#10348)\nstdout:\n{}\nstderr:\n{}",
        run.status.code(),
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );

    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        stdout.contains("nodes=16000 expected=16000 truncated=0"),
        "every chain must still be intact and whole; got: {stdout}"
    );
}
