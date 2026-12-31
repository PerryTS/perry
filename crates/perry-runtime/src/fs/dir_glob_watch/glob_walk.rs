//! The directory walk behind `fs.glob*` and `Bun.Glob`: one pattern segment at
//! a time, as node does, so that a directory is listed only when a segment asks
//! for its names. `/et*` lists `/` and nothing below it.

use super::glob::{glob_engine_error, glob_segment_regex, split_top_level};
use super::*;
use crate::agent_state::fs;
use crate::gc::RuntimeHandleScope;
use crate::regex::perex_glob::GlobProgram;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

pub(super) struct WalkOptions<'a> {
    /// The absolute directory that relative patterns start in.
    pub(super) cwd: &'a str,
    pub(super) follow_symlinks: bool,
    /// Wildcards also match names that start with a dot.
    pub(super) dot: bool,
    pub(super) ignore_case: bool,
}

/// A path the pattern names. `path` is relative to the cwd (`.` for itself)
/// unless the pattern is absolute; `actual` is always absolute.
pub(super) struct Found {
    pub(super) path: String,
    pub(super) actual: String,
    pub(super) kind: DirentKind,
}

/// What the caller decides during the walk.
pub(super) trait Visitor {
    /// A match. The same path can be reported more than once.
    fn found(&mut self, found: Found) -> Result<(), f64>;
    /// Whether the walk may go through `path`.
    fn enter(&mut self, _found: &Found) -> Result<bool, f64> {
        Ok(true)
    }
    /// Whether `**` may look at this entry of a directory.
    fn accept_name(&mut self, _name: &str, _found: &Found) -> Result<bool, f64> {
        Ok(true)
    }
}

enum Segment<'s> {
    Literal(String),
    Magic {
        program: GlobProgram<'s>,
        dot: bool,
    },
    GlobStar,
    /// The trailing slash of `a/`: only a directory matches.
    Directory,
}

impl<'s> Segment<'s> {
    fn matches(&self, name: &str) -> Result<bool, f64> {
        match self {
            Self::Literal(text) => Ok(text == name),
            Self::Magic { program, dot } => Ok((*dot || !name.starts_with('.'))
                && program.is_match(name).map_err(glob_engine_error)?),
            Self::GlobStar | Self::Directory => Ok(false),
        }
    }
}

/// The alternatives of `a{b,c}d`, each a pattern without that brace.
fn expand_braces(pattern: &str) -> Vec<String> {
    let chars: Vec<char> = pattern.chars().collect();
    let text = |range: std::ops::Range<usize>| chars[range].iter().collect::<String>();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' {
            i = chars[i..]
                .iter()
                .position(|c| *c == ']')
                .map_or(i, |n| i + n);
        } else if chars[i] == '{' {
            let mut pos = i + 1;
            if let Some(inner) = super::glob::take_balanced(&chars, &mut pos, '{', '}') {
                let parts = split_top_level(&inner, ',');
                if parts.len() > 1 {
                    let (head, tail) = (text(0..i), text(pos..chars.len()));
                    let whole = parts.iter().map(|part| format!("{head}{part}{tail}"));
                    return whole.flat_map(|pattern| expand_braces(&pattern)).collect();
                }
            }
        }
        i += 1;
    }
    vec![pattern.to_string()]
}

fn is_literal(segment: &str) -> bool {
    !segment.contains(['*', '?', '['])
        && !["@(", "+(", "!("].iter().any(|open| segment.contains(open))
        && !segment.contains(['{', '}'])
}

/// The segments of one brace-free pattern. `None` when one is no valid glob, or
/// when the pattern names nothing but the cwd or its parents, which node leaves
/// without a match. `programs` roots the segments' programs, which go onto the
/// Rust heap.
fn parse<'s>(
    scope: &'s RuntimeHandleScope,
    pattern: &str,
    options: &WalkOptions<'_>,
    programs: &mut crate::gc::RootedSlice<'s>,
) -> Result<Option<Vec<Segment<'s>>>, f64> {
    let mut parts: Vec<&str> = Vec::new();
    for part in pattern.split('/').filter(|part| !matches!(*part, "" | ".")) {
        let last = parts.last().copied();
        if part == ".." && last.is_some_and(|last| !matches!(last, ".." | "**")) {
            parts.pop();
        } else if part != "**" || last != Some("**") {
            parts.push(part);
        }
    }
    if parts.iter().all(|part| *part == "..") {
        return Ok(None);
    }
    let mut segments = Vec::with_capacity(parts.len() + 1);
    for part in parts {
        segments.push(if part == "**" {
            Segment::GlobStar
        } else if is_literal(part) {
            Segment::Literal(part.to_string())
        } else {
            let Some(program) = glob_segment_regex(scope, part, options.ignore_case)? else {
                return Ok(None);
            };
            programs.push(program.root());
            let dot = options.dot || part.starts_with('.');
            Segment::Magic { program, dot }
        });
    }
    if pattern.ends_with('/') {
        segments.push(Segment::Directory);
    }
    Ok(Some(segments))
}

/// `path` and one more segment, normalized by its text as `path.join` does.
fn join(path: &str, segment: &str) -> String {
    if segment != ".." {
        return match path {
            "." => segment.to_string(),
            _ if path.ends_with('/') => format!("{path}{segment}"),
            _ => format!("{path}/{segment}"),
        };
    }
    match path.rsplit_once('/') {
        _ if path == "." => "..".to_string(),
        _ if path == ".." || path.ends_with("/..") => format!("{path}/.."),
        None => ".".to_string(),
        Some((_, "")) => path.to_string(),
        Some((parent, _)) if parent.is_empty() || parent.ends_with(':') => format!("{parent}/"),
        Some((parent, _)) => parent.to_string(),
    }
}

/// `path` made absolute against `cwd`. A rooted path without a drive (`/tmp` on
/// Windows) stays as it is: the system reads it on the current drive.
fn absolute(cwd: &str, path: &str) -> String {
    if std::path::Path::new(path).has_root() {
        return path.to_string();
    }
    let cwd = match cwd.trim_end_matches('/') {
        "" => "/",
        trimmed if trimmed.ends_with(':') => cwd,
        trimmed => trimmed,
    };
    path.split('/')
        .filter(|part| *part != ".")
        .fold(cwd.to_string(), |path, part| join(&path, part))
}

struct Item {
    path: String,
    /// The segments still to be matched against the entries of `path`.
    indexes: Vec<usize>,
    /// The real paths of the directories above, when links are followed.
    ancestors: Rc<Vec<PathBuf>>,
}

struct Walk<'a, 's, V> {
    options: &'a WalkOptions<'a>,
    segments: Vec<Segment<'s>>,
    visitor: &'a mut V,
    stack: Vec<Item>,
}

impl<V: Visitor> Walk<'_, '_, V> {
    fn at(&self, path: String) -> Option<Found> {
        let actual = absolute(self.options.cwd, &path);
        let kind = DirentKind::from_file_type(&fs::symlink_metadata(&actual).ok()?.file_type());
        Some(Found { path, actual, kind })
    }

    fn enter(
        &mut self,
        found: Found,
        indexes: Vec<usize>,
        ancestors: &Rc<Vec<PathBuf>>,
    ) -> Result<(), f64> {
        if self.visitor.enter(&found)? {
            self.stack.push(Item {
                path: found.path,
                indexes,
                ancestors: ancestors.clone(),
            });
        }
        Ok(())
    }

    /// What needs no listing of the directory; whether some segment does.
    fn without_listing(&mut self, item: &Item) -> Result<bool, f64> {
        let last = self.segments.len() - 1;
        let mut lists = false;
        for &index in &item.indexes {
            let literal = match &self.segments[index] {
                Segment::Magic { .. } => {
                    lists = true;
                    continue;
                }
                Segment::Literal(name) => name.clone(),
                Segment::Directory => {
                    if let Some(found) = self.at(item.path.clone())
                        && fs::is_dir(&found.actual)
                    {
                        self.visitor.found(found)?;
                    }
                    continue;
                }
                // `**` also stands for no directory at all.
                Segment::GlobStar => {
                    lists = true;
                    let directory =
                        matches!(self.segments.get(index + 1), Some(Segment::Directory));
                    if (index == last || directory)
                        && let Some(found) = self.at(item.path.clone())
                        && (!directory || fs::is_dir(&found.actual))
                    {
                        self.visitor.found(found)?;
                    }
                    if !matches!(self.segments.get(index + 1), Some(Segment::Literal(next)) if next == "..")
                    {
                        continue;
                    }
                    "..".to_string()
                }
            };
            // The segment that `literal` is.
            let index = index + usize::from(matches!(self.segments[index], Segment::GlobStar));
            let Some(found) = self.at(join(&item.path, &literal)) else {
                continue;
            };
            if index == last {
                self.visitor.found(found)?;
            } else {
                self.enter(found, vec![index + 1], &item.ancestors)?;
            }
        }
        Ok(lists)
    }

    fn visit(&mut self, item: Item) -> Result<(), f64> {
        if !self.without_listing(&item)? {
            return Ok(());
        }
        let last = self.segments.len() - 1;
        let directory = absolute(self.options.cwd, &item.path);
        let mut ancestors = item.ancestors.clone();
        if self.options.follow_symlinks
            && let Ok(real) = fs::canonicalize(&directory)
        {
            if ancestors.contains(&real) {
                return Ok(());
            }
            Rc::make_mut(&mut ancestors).push(real);
        }
        let Ok(entries) = fs::read_dir(&directory) else {
            return Ok(());
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            let actual = join(&directory, &name);
            let is_directory = file_type.is_dir()
                || (self.options.follow_symlinks && file_type.is_symlink() && fs::is_dir(&actual));
            let entry = || Found {
                path: join(&item.path, &name),
                actual: actual.clone(),
                kind: DirentKind::from_file_type(&file_type),
            };
            let mut is_found = false;
            let mut next = Vec::new();
            for &index in &item.indexes {
                let matched = match &self.segments[index] {
                    Segment::Literal(_) | Segment::Directory => continue,
                    Segment::Magic { .. } if self.segments[index].matches(&name)? => index,
                    Segment::Magic { .. } => continue,
                    Segment::GlobStar => {
                        let after = match self.segments.get(index + 1) {
                            Some(segment) => segment.matches(&name)?,
                            None => false,
                        };
                        if (name.starts_with('.') && !self.options.dot && !after)
                            || !self.visitor.accept_name(&name, &entry())?
                        {
                            continue;
                        }
                        if is_directory {
                            next.push(index);
                        } else {
                            is_found |= index == last;
                        }
                        if !after {
                            continue;
                        }
                        if is_directory && index + 1 == last {
                            // Its own entries are looked at without `**` too.
                            next.push(index + 1);
                        }
                        index + 1
                    }
                };
                if matched == last {
                    is_found = true;
                } else if is_directory {
                    next.push(matched + 1);
                }
            }
            if is_found {
                self.visitor.found(entry())?;
            }
            if !next.is_empty() {
                self.enter(entry(), next, &ancestors)?;
            }
        }
        Ok(())
    }
}

/// Report to `visitor` every path that `pattern` (with `/` separators) names.
pub(super) fn walk(
    pattern: &str,
    options: &WalkOptions<'_>,
    visitor: &mut impl Visitor,
) -> Result<(), f64> {
    let start = if std::path::Path::new(pattern).has_root() {
        pattern.split_inclusive('/').next().unwrap_or("/")
    } else {
        "."
    };
    for pattern in expand_braces(&pattern[if start == "." { 0 } else { start.len() }..]) {
        let scope = RuntimeHandleScope::new();
        let mut programs = crate::gc::RootedSlice::new();
        let Some(segments) = parse(&scope, &pattern, options, &mut programs)? else {
            continue;
        };
        // Two `**`, or one with a way back up, reach a directory by many ways.
        let ways = |segment: &Segment<'_>| match segment {
            Segment::GlobStar => 1,
            Segment::Literal(name) if name == ".." => 1,
            _ => 0,
        };
        let mut seen = (segments.iter().map(ways).sum::<usize>() > 1).then(HashSet::new);
        let mut walk = Walk {
            options,
            segments,
            visitor: &mut *visitor,
            stack: vec![Item {
                path: start.to_string(),
                indexes: vec![0],
                ancestors: Rc::default(),
            }],
        };
        while let Some(mut item) = walk.stack.pop() {
            if let Some(seen) = &mut seen {
                item.indexes
                    .retain(|index| seen.insert((item.path.clone(), *index)));
            }
            walk.visit(item)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[derive(Default)]
    struct Paths(Vec<String>);
    #[cfg(unix)]
    impl Visitor for Paths {
        fn found(&mut self, found: Found) -> Result<(), f64> {
            self.0.push(found.path);
            Ok(())
        }
    }

    #[cfg(unix)]
    fn run(cwd: &str, pattern: &str) -> Vec<String> {
        let options = WalkOptions {
            cwd,
            follow_symlinks: false,
            dot: false,
            ignore_case: false,
        };
        let mut paths = Paths::default();
        walk(pattern, &options, &mut paths).unwrap();
        paths.0.sort();
        paths.0.dedup();
        paths.0
    }

    #[test]
    fn braces_expand_across_segments() {
        assert_eq!(expand_braces("a/{b/c,d}/{e,f}").len(), 4);
        assert_eq!(expand_braces("{a}"), ["{a}"]);
        assert_eq!(expand_braces("[{]a,b}"), ["[{]a,b}"]);
    }

    /// A pattern without `**` lists only the directories its segments name: one
    /// that cannot be listed makes no difference beside them.
    #[cfg(unix)]
    #[test]
    fn a_listing_is_made_only_where_a_segment_asks_for_names() {
        let root = std::env::temp_dir().join(format!("perry-glob-walk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(root.join("a/b/1.txt"), "").unwrap();
        // A link to its parent: a walk that followed it would not end.
        std::os::unix::fs::symlink("..", root.join("a/up")).unwrap();
        let cwd = root.to_str().unwrap();
        assert_eq!(run(cwd, "*"), ["a"]);
        assert_eq!(run(cwd, "**/*.txt"), ["a/b/1.txt"]);
        assert_eq!(run(cwd, "a/up/*"), ["a/up/a"]);
        assert_eq!(run(cwd, "a/**/../*"), ["a", "a/b", "a/up"]);
        assert_eq!(run(cwd, "**/"), [".", "a", "a/b"]);
        assert!(run("/", "/et*").iter().any(|i| i == "/etc"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
