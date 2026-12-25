//! The import edges the pipeline resolves again after the module walk.
//!
//! Every module's options are prepared several times, and each preparation
//! follows its imports through the re-export chains behind them, so one edge
//! is asked for once per importer, name and pass. [`Edges`] asks the file
//! system once per edge. It borrows the compilation context, so no setting a
//! resolution reads can change while it answers.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use perry_hir::ModuleKind;

use super::{resolve_import_with_context, CompilationContext};

type Resolved = Option<(PathBuf, ModuleKind)>;

/// [`resolve_import_with_context`] by (importer's directory, specifier), the
/// identity `cached_resolve_import` uses during the walk.
pub(in crate::commands::compile) struct Edges<'a> {
    ctx: &'a CompilationContext,
    known: RwLock<HashMap<PathBuf, HashMap<String, Resolved>>>,
    verify: bool,
}

impl<'a> Edges<'a> {
    pub(in crate::commands::compile) fn new(ctx: &'a CompilationContext) -> Self {
        Self {
            ctx,
            known: RwLock::default(),
            verify: super::super::incr_verify::enabled(),
        }
    }

    pub(in crate::commands::compile) fn resolve(&self, source: &str, importer: &Path) -> Resolved {
        let dir = importer.parent().unwrap_or(importer);
        let known = {
            let known = self.known.read().unwrap_or_else(|e| e.into_inner());
            known.get(dir).and_then(|edges| edges.get(source)).cloned()
        };
        if let Some(known) = known {
            if self.verify {
                let now = resolve_import_with_context(source, importer, self.ctx);
                assert!(
                    now == known,
                    "internal error: the edge {source:?} of {} resolved to {known:?} before and to {now:?} now",
                    importer.display()
                );
            }
            return known;
        }
        let resolved = resolve_import_with_context(source, importer, self.ctx);
        let mut known = self.known.write().unwrap_or_else(|e| e.into_inner());
        known
            .entry(dir.to_path_buf())
            .or_default()
            .insert(source.to_string(), resolved.clone());
        resolved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> (tempfile::TempDir, CompilationContext) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        for file in ["dep.ts", "main.ts", "sub/dep.ts", "sub/main.ts"] {
            std::fs::write(dir.path().join(file), "export const x = 1;\n").unwrap();
        }
        let root = dir.path().canonicalize().unwrap();
        (dir, CompilationContext::new(root))
    }

    #[test]
    fn an_edge_belongs_to_its_importers_directory() {
        let (_dir, ctx) = project();
        let edges = Edges::new(&ctx);
        for importer in ["main.ts", "sub/main.ts", "main.ts", "sub/main.ts"] {
            let importer = ctx.project_root.join(importer);
            for source in ["./dep", "./missing"] {
                assert_eq!(
                    edges.resolve(source, &importer),
                    resolve_import_with_context(source, &importer, &ctx)
                );
            }
        }
    }

    #[test]
    #[should_panic(expected = "resolved to")]
    fn the_check_finds_an_edge_that_moved() {
        let (dir, ctx) = project();
        let edges = Edges {
            verify: true,
            ..Edges::new(&ctx)
        };
        let importer = ctx.project_root.join("main.ts");
        assert!(edges.resolve("./dep", &importer).is_some());
        std::fs::remove_file(dir.path().join("dep.ts")).unwrap();
        edges.resolve("./dep", &importer);
    }
}
