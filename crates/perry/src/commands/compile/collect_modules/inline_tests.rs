//! `--emit-types` collects without call inlining, so every source call of a
//! function still reaches its parameters, while the inliner's other passes
//! still run.

use super::collect_modules;
use crate::OutputFormat;
use crate::commands::compile::CompilationContext;
use crate::commands::progress::VerboseProgress;
use std::collections::HashSet;

/// The entry module of `source` after collection.
fn collected(source: &str, inline_functions: bool) -> perry_hir::Module {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("main.js");
    std::fs::write(&entry, source).unwrap();
    let mut ctx = CompilationContext::new(dir.path().to_path_buf());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    ctx.inline_functions = inline_functions;
    let progress = VerboseProgress::new(OutputFormat::Text, 0);
    collect_modules(
        &entry,
        &mut ctx,
        &mut HashSet::new(),
        super::WalkMode {
            format: OutputFormat::Text,
            target: None,
            class_ids: &perry_hir::ClassIds::sequential(1),
            skip_transforms: false,
            progress: &progress,
        },
        None,
    )
    .expect("fixture collects");
    ctx.native_modules
        .into_values()
        .next()
        .expect("entry module")
}

#[test]
fn without_the_inliner_every_source_call_remains() {
    let source = "function getLength(x) { return x.length; }\n\
                  console.log(getLength(\"hello\"));\n\
                  console.log(getLength([1, 2, 3]));\n";
    let function_refs = |inline| {
        format!("{:?}", collected(source, inline).init)
            .matches("FuncRef(")
            .count()
    };
    assert!(function_refs(false) > function_refs(true));
}

#[test]
fn without_call_inlining_the_inliners_other_passes_still_run() {
    let source = "function imul(a, b) {\n\
                    const ah = (a >>> 16) & 0xffff;\n\
                    const al = a & 0xffff;\n\
                    const bh = (b >>> 16) & 0xffff;\n\
                    const bl = b & 0xffff;\n\
                    return ((al * bl) + (((ah * bl + al * bh) << 16) >>> 0)) | 0;\n\
                  }\n\
                  console.log(imul(3, 4));\n";
    for inline in [true, false] {
        let init = format!("{:?}", collected(source, inline).init);
        assert!(init.contains("MathImul"), "inline={inline}: {init}");
    }
}
