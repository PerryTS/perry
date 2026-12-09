//! CASCADE16 rule FSYNCSYNC: `fs.fsyncSync(fd)` and `fs.fdatasyncSync(fd)`
//! are declared at their bodies (perry-runtime `fs/fd_sync_ops.rs`): the fd
//! is a number (a non-number throws after a shallow inspection), an fd that
//! is not open throws EBADF, the result is `undefined`. sonic-boom's
//! `fs.fsyncSync(this.fd)` was the undeclared native's ⊤ result.

use super::*;

fn stop_blocks(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

/// sonic-boom's flushSync: write, then fsyncSync the fd; the result is read.
#[test]
fn fsync_sync_result_is_undefined_not_unknown() {
    let stops = stop_blocks(
        "import * as fs from \"fs\";\n\
         class S { fd: number; constructor(fd: number) { this.fd = fd; } }\n\
         const s = new S(fs.openSync(\"/tmp/cascade16-fsync\", \"a\"));\n\
         fs.writeSync(s.fd, \"x\");\n\
         const r: any = fs.fsyncSync(s.fd);\n\
         console.log(r === undefined, typeof r);\n",
    );
    assert!(stops.is_empty(), "{stops:#?}");
}

/// The data-only twin, same contract.
#[test]
fn fdatasync_sync_result_is_undefined_not_unknown() {
    let stops = stop_blocks(
        "import * as fs from \"fs\";\n\
         const fd = fs.openSync(\"/tmp/cascade16-fdatasync\", \"a\");\n\
         const r: any = fs.fdatasyncSync(fd);\n\
         console.log(r === undefined);\n",
    );
    assert!(stops.is_empty(), "{stops:#?}");
}
