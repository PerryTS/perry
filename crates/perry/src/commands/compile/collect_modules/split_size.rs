//! Estimate namespace expansion by walking the already collected HIR graph.
use super::*;
use perry_parser::reads::AskPath;

fn resolved(ctx: &ModuleWalk<'_>, from: &Path, source: &str) -> Option<PathBuf> {
    if let Some(path) = ctx.view.finished_import(from, source) {
        return Some(path.clone());
    }
    let parent = from.parent()?;
    if let Some(Some((path, _))) = ctx.resolved_import(&(source.to_owned(), parent.to_owned())) {
        return Some(path.clone());
    }
    // Collection resolves against the lexical importer first. Reuse that
    // existing graph edge when the worktree/fixture path is a symlink.
    let known = ctx.resolved_imports_of(source).into_iter();
    let mut from_parent = known.filter(|(base, _)| {
        let base = if base.as_os_str().is_empty() {
            Path::new(".")
        } else {
            base.as_path()
        };
        base.ask_canonicalize().ok().as_deref() == Some(parent)
    });
    from_parent.next().map(|(_, path)| path)
}

fn exports(
    ctx: &ModuleWalk<'_>,
    path: &PathBuf,
    seen: &mut Vec<PathBuf>,
    include_default: bool,
) -> usize {
    if seen.contains(path) {
        return 0;
    }
    let Some(counts) = ctx.view.export_counts(path) else {
        return 0;
    };
    seen.push(path.clone());
    let mut n = counts.named + counts.namespaces;
    if include_default {
        n += counts.default;
    }
    for source in &counts.stars {
        if let Some(path) = resolved(ctx, path, source) {
            n += exports(ctx, &path, seen, false);
        }
    }
    // The per-query walk visits each module once, stopping both cycles and
    // shared star subgraphs. No export-size map survives the walk.
    n
}

pub(super) fn namespace_members(ctx: &ModuleWalk<'_>, from: &Path, source: &str) -> usize {
    let path = if Path::new(source).is_absolute() {
        Some(PathBuf::from(source))
    } else {
        resolved(ctx, from, source)
    };
    path.map(|path| exports(ctx, &path, &mut Vec::new(), true))
        .unwrap_or(0)
}
