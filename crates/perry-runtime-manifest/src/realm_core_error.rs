//! The own properties a runtime producer gives a core error before it is
//! thrown, read from perry-runtime's source (no hand list).
//!
//! A core error (`exception::CoreError`, thrown by `throw_core`) owns
//! `message`, `stack`, `name` and the primitives its producer writes
//! (`code`, `errno`, `syscall`, `path`, ...). Its one writer of a
//! non-primitive own value is `CoreError::with_own_string_array(key, items)`
//! (error.rs): every call names its key as a string literal, and the
//! compiler's realm table lists each (`CORE_ERROR_OWN`), so the facts solver
//! gives the shared core-error token exactly those own properties.
//!
//! Table generation fails when a call's key is not a literal, or when
//! non-test runtime code writes an own property of literal kind
//! `ExoticKind::Error` (`exotic_set_property`) outside that one function.

use super::{closing_paren, info, tokens, Token};
use std::fmt::Write;
use std::path::{Path, PathBuf};

/// The typed writer (error.rs) and the one function allowed to write an
/// `ExoticKind::Error` own property by literal kind.
const WRITER: &str = "with_own_string_array";

/// Each declared write: key, value kind, source file (relative to the
/// crates directory) and line.
pub(super) fn scan(source: &str, path: &str) -> Result<Vec<(String, &'static str, usize)>, String> {
    if !source.contains(WRITER) && !source.contains("ExoticKind") {
        return Ok(Vec::new());
    }
    let ts = tokens(source)?;
    let skip = test_ranges(&ts)?;
    let fns = fn_ranges(&ts)?;
    let line = |at: usize| {
        source[..ts[at].start]
            .bytes()
            .filter(|&b| b == b'\n')
            .count()
            + 1
    };
    let in_test = |i: usize| skip.iter().any(|&(a, b)| a <= i && i <= b);
    let enclosing = |i: usize| {
        fns.iter()
            .filter(|&&(_, a, b)| a <= i && i <= b)
            .min_by_key(|&&(_, a, b)| b - a)
            .map(|&(name, _, _)| name)
    };
    let mut out = Vec::new();
    for i in 1..ts.len() {
        if in_test(i) {
            continue;
        }
        // `.with_own_string_array("key", items)`
        if ts[i].text == WRITER
            && ts[i - 1].text == "."
            && ts.get(i + 1).is_some_and(|t| t.text == "(")
        {
            let close = closing_paren(&ts, i + 1)?;
            let args = info::split(&ts[i + 2..close], ",");
            let key = match args.first() {
                Some([t]) => t.string.clone(),
                _ => None,
            }
            .ok_or_else(|| format!("{path}:{}: {WRITER} needs a string literal key", line(i)))?;
            out.push((key, "StringArray", line(i)));
        }
        // `exotic_set_property(.., ExoticKind::Error, ..)` outside the writer.
        if ts[i].text == "exotic_set_property" && ts.get(i + 1).is_some_and(|t| t.text == "(") {
            let close = closing_paren(&ts, i + 1)?;
            let literal_error = ts[i + 2..close].windows(4).any(|w| {
                w[0].text == "ExoticKind"
                    && w[1].text == ":"
                    && w[2].text == ":"
                    && w[3].text == "Error"
            });
            if literal_error && enclosing(i) != Some(WRITER) {
                return Err(format!(
                    "{path}:{}: a runtime write of an Error own property goes through CoreError::{WRITER} (realm_core_error.rs)",
                    line(i)
                ));
            }
        }
    }
    Ok(out)
}

/// `#[cfg(test)] mod name { .. }` bodies.
fn test_ranges(ts: &[Token<'_>]) -> Result<Vec<(usize, usize)>, String> {
    let mut out = Vec::new();
    for i in 0..ts.len() {
        let attr: Vec<&str> = ts[i..].iter().take(7).map(|t| t.text).collect();
        if attr == ["#", "[", "cfg", "(", "test", ")", "]"] {
            let mut j = i + 7;
            while ts.get(j).is_some_and(|t| t.text == "#") {
                j = close_bracket(ts, j + 1)? + 1;
            }
            if ts.get(j).is_some_and(|t| t.text == "mod")
                && ts.get(j + 2).is_some_and(|t| t.text == "{")
            {
                out.push((j, close_brace(ts, j + 2)?));
            }
        }
    }
    Ok(out)
}

/// Every `fn name .. { body }`: name and token range of the body.
fn fn_ranges<'s>(ts: &[Token<'s>]) -> Result<Vec<(&'s str, usize, usize)>, String> {
    let mut out = Vec::new();
    for i in 0..ts.len().saturating_sub(1) {
        let named = ts[i + 1]
            .text
            .chars()
            .next()
            .is_some_and(|c| c.is_alphabetic() || c == '_');
        if ts[i].text != "fn" || !named {
            continue;
        }
        let Some(open) = ts[i + 1..]
            .iter()
            .position(|t| t.text == "{" || t.text == ";")
        else {
            continue;
        };
        let open = i + 1 + open;
        if ts[open].text == ";" {
            continue;
        }
        out.push((ts[i + 1].text, open, close_brace(ts, open)?));
    }
    Ok(out)
}

fn close_brace(ts: &[Token<'_>], open: usize) -> Result<usize, String> {
    close(ts, open, "{", "}")
}

fn close_bracket(ts: &[Token<'_>], open: usize) -> Result<usize, String> {
    close(ts, open, "[", "]")
}

fn close(ts: &[Token<'_>], open: usize, o: &str, c: &str) -> Result<usize, String> {
    let mut depth = 0;
    for (i, t) in ts.iter().enumerate().skip(open) {
        if t.text == o {
            depth += 1;
        } else if t.text == c {
            depth -= 1;
            if depth == 0 {
                return Ok(i);
            }
        }
    }
    Err(format!("unterminated {o}"))
}

fn test_file(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name.ends_with("tests.rs")
        || name.ends_with("_test.rs")
        || path.components().any(|c| c.as_os_str() == "tests")
}

/// The compiler table `CORE_ERROR_OWN` of perry-runtime's source
/// (`runtime_src`: its `src` directory).
pub fn compiler_table(runtime_src: &Path) -> Result<String, String> {
    let runtime_src = runtime_src.canonicalize().map_err(|e| e.to_string())?;
    let crates = runtime_src
        .parent()
        .and_then(Path::parent)
        .ok_or("runtime source has no crates parent")?;
    let mut files: Vec<PathBuf> = Vec::new();
    super::source_files(&runtime_src, &mut files).map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    for file in files.iter().filter(|f| !test_file(f)) {
        let source = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
        let path = file
            .strip_prefix(crates)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        for (key, value, line) in scan(&source, &path)? {
            rows.push((key, value, path.clone(), line));
        }
    }
    let mut output = "pub static CORE_ERROR_OWN: &[CoreErrorOwn] = &[\n".to_string();
    for (key, value, path, line) in rows {
        writeln!(
            output,
            "    CoreErrorOwn {{ key: {key:?}, value: CoreErrorOwnValue::{value}, source: {path:?}, line: {line} }},"
        )
        .unwrap();
    }
    output.push_str("];\n");
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::scan;

    #[test]
    fn a_literal_key_is_declared_and_other_error_writes_fail() {
        let ok =
            r#"fn f(e: CoreError) -> CoreError { e.with_own_string_array("requireStack", &[&b]) }"#;
        assert_eq!(
            scan(ok, "x.rs").unwrap(),
            vec![("requireStack".into(), "StringArray", 1)]
        );
        let dynamic = r#"fn f(e: CoreError, k: &'static str) { e.with_own_string_array(k, &[]); }"#;
        assert!(scan(dynamic, "x.rs").is_err());
        let direct = "fn g() { exotic_set_property(a, ExoticKind::Error, \"k\", v, r); }";
        assert!(scan(direct, "x.rs").is_err());
        let writer =
            "fn with_own_string_array() { exotic_set_property(a, ExoticKind::Error, key, v, r); }";
        assert!(scan(writer, "x.rs").unwrap().is_empty());
        let test = "#[cfg(test)] mod tests { fn g() { exotic_set_property(a, ExoticKind::Error, \"k\", v, r); } }";
        assert!(scan(test, "x.rs").unwrap().is_empty());
    }
}
