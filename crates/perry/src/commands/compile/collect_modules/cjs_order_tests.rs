//! The order `require.cache` declares its keys in: Node's static load order.

use super::collect_modules;
use crate::OutputFormat;
use crate::commands::compile::CompilationContext;
use crate::commands::progress::VerboseProgress;
use std::collections::HashSet;

/// The file names of the declared cache keys, in declaration order, after
/// collecting `files` (the first is the entry).
fn declared(files: &[(&str, &str)]) -> Vec<String> {
    let dir = tempfile::tempdir().expect("tempdir");
    for (name, source) in files {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let entry = dir.path().join(files[0].0);
    let mut ctx = CompilationContext::new(dir.path().to_path_buf());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    collect_modules(
        &entry,
        &mut ctx,
        &mut HashSet::new(),
        super::WalkMode {
            format: OutputFormat::Text,
            target: None,
            class_ids: &perry_hir::ClassIds::sequential(1),
            skip_transforms: false,
            progress: &VerboseProgress::new(OutputFormat::Text, 0),
        },
        None,
    )
    .expect("collect modules");
    let support = std::fs::read_to_string(ctx.cjs_support_path.unwrap()).unwrap();
    let start = support.find("__perry_declared_keys(").unwrap() + "__perry_declared_keys(".len();
    let keys = &support[start..start + support[start..].find(");").unwrap()];
    keys.split(", ")
        .map(|key| {
            let key: String = serde_json::from_str(key).unwrap();
            key.rsplit(['/', '\\']).next().unwrap().to_string()
        })
        .collect()
}

#[test]
fn chain_is_declared_from_the_entry_down() {
    assert_eq!(
        declared(&[
            ("main.js", "require('./a'); module.exports = 1;"),
            ("a.js", "require('./b'); module.exports = 1;"),
            ("b.js", "module.exports = 1;"),
        ]),
        ["main.js", "a.js", "b.js"]
    );
}

#[test]
fn diamond_is_declared_in_preorder_of_source_order() {
    // Path order (b before c) differs from source order.
    assert_eq!(
        declared(&[
            ("main.js", "require('./c'); require('./b');"),
            ("b.js", "require('./d'); module.exports = 1;"),
            ("c.js", "require('./d'); module.exports = 1;"),
            ("d.js", "module.exports = 1;"),
        ]),
        ["main.js", "c.js", "d.js", "b.js"]
    );
}

#[test]
fn cycle_visits_each_module_once() {
    assert_eq!(
        declared(&[
            ("main.js", "require('./a');"),
            ("a.js", "require('./b'); module.exports = 1;"),
            (
                "b.js",
                "require('./a'); require('./main'); module.exports = 1;"
            ),
        ]),
        ["main.js", "a.js", "b.js"]
    );
}

#[test]
fn esm_entry_orders_commonjs_leaves_by_import() {
    assert_eq!(
        declared(&[
            (
                "main.mjs",
                "import './z.mjs'; import y from './y.cjs'; console.log(y);"
            ),
            ("z.mjs", "import './x.cjs';"),
            ("x.cjs", "require('./w.cjs'); module.exports = 1;"),
            ("w.cjs", "module.exports = 1;"),
            ("y.cjs", "module.exports = 1;"),
        ]),
        ["x.cjs", "w.cjs", "y.cjs"]
    );
}

#[test]
fn a_module_no_static_edge_reaches_comes_last() {
    // `import()` is not a load-time edge.
    assert_eq!(
        declared(&[
            (
                "main.js",
                "import('./a.cjs'); require('./b.cjs'); module.exports = 1;"
            ),
            ("a.cjs", "module.exports = 1;"),
            ("b.cjs", "module.exports = 1;"),
        ]),
        ["main.js", "b.cjs", "a.cjs"]
    );
}
