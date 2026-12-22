//! `--emit-types` collects without the inliner, so every source call of a
//! function still reaches its parameters.

use super::collect_modules;
use crate::commands::compile::CompilationContext;
use crate::commands::progress::VerboseProgress;
use crate::OutputFormat;
use std::collections::HashSet;

/// The function references left in the entry module's init.
fn function_refs(inline_functions: bool) -> usize {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("main.js");
    std::fs::write(
        &entry,
        "function getLength(x) { return x.length; }\n\
         console.log(getLength(\"hello\"));\n\
         console.log(getLength([1, 2, 3]));\n",
    )
    .unwrap();
    let mut ctx = CompilationContext::new(dir.path().to_path_buf());
    ctx.entry_canonical = Some(entry.canonicalize().unwrap());
    ctx.inline_functions = inline_functions;
    let progress = VerboseProgress::new(OutputFormat::Text, 0);
    collect_modules(
        &entry,
        &mut ctx,
        &mut HashSet::new(),
        OutputFormat::Text,
        None,
        &mut 1,
        false,
        &progress,
        None,
    )
    .expect("fixture collects");
    let module = ctx.native_modules.values().next().expect("entry module");
    format!("{:?}", module.init).matches("FuncRef(").count()
}

#[test]
fn without_the_inliner_every_source_call_remains() {
    assert!(function_refs(false) > function_refs(true));
}
