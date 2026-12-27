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

/// Where the re-exports of a module's name lead: the module there, `None` for
/// the module asked about, and the name there.
pub(in crate::commands::compile) type ReexportEnd = (Option<PathBuf>, String);

/// [`ReexportEnd`] by module path, as an import spells it, and exported name.
/// A property of the finished module graph, so it holds as long as the
/// [`Edges`] it was found with.
pub(in crate::commands::compile) struct ReexportEnds {
    known: RwLock<HashMap<String, HashMap<String, ReexportEnd>>>,
    verify: bool,
}

impl Default for ReexportEnds {
    fn default() -> Self {
        Self {
            known: RwLock::default(),
            verify: super::super::incr_verify::enabled(),
        }
    }
}

impl ReexportEnds {
    /// The end known for `name` of the module at `path`, else what `find` says.
    pub(in crate::commands::compile) fn get_or_find(
        &self,
        path: &str,
        name: &str,
        find: impl FnOnce() -> ReexportEnd,
    ) -> ReexportEnd {
        let known = {
            let known = self.known.read().unwrap_or_else(|e| e.into_inner());
            known.get(path).and_then(|names| names.get(name)).cloned()
        };
        if let Some(known) = known {
            if self.verify {
                let now = find();
                assert!(
                    now == known,
                    "internal error: the re-export {name:?} of {path} led to {known:?} before and to {now:?} now"
                );
            }
            return known;
        }
        let end = find();
        let mut known = self.known.write().unwrap_or_else(|e| e.into_inner());
        known
            .entry(path.to_owned())
            .or_default()
            .insert(name.to_owned(), end.clone());
        end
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
    fn a_reexport_chain_is_followed_once() {
        let ends = ReexportEnds::default();
        let end = |module: &Path| (Some(module.to_path_buf()), "there".to_string());
        #[cfg(unix)]
        let module = {
            use std::os::unix::ffi::OsStrExt;
            Path::new(std::ffi::OsStr::from_bytes(b"/not-utf8-\xff.ts"))
        };
        #[cfg(not(unix))]
        let module = Path::new("/end.ts");
        for _ in 0..2 {
            assert_eq!(ends.get_or_find("/a.ts", "x", || end(module)), end(module));
        }
        let other = || (None, "y".to_string());
        assert_eq!(ends.get_or_find("/a.ts", "y", other), other());
        assert_eq!(ends.get_or_find("/b.ts", "x", other), other());
        assert_eq!(ends.get_or_find("/a.ts", "x", other), end(module));
    }

    #[test]
    #[should_panic(expected = "led to")]
    fn the_check_finds_an_end_that_moved() {
        let ends = ReexportEnds {
            verify: true,
            ..Default::default()
        };
        ends.get_or_find("/a.ts", "x", || (None, "x".to_string()));
        ends.get_or_find("/a.ts", "x", || (None, "y".to_string()));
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
