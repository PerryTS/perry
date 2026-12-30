//! P3 B1 (REVIEW-p3 D2): every non-test use of
//! `prim::NUM` in perry-wpfacts has a row in `NUM_SEEDS.md` citing the runtime
//! function or lowering that produces the value. A row names the function the
//! use is in, and the uses are counted per function: moving a line does not
//! break the test; adding a seed does, until its row (and its audit) is added.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The function (or module constant or static) whose definition `code` opens.
fn item_name(code: &str) -> Option<&str> {
    let top_level = !code.starts_with(' ');
    let mut words = code.split_whitespace().peekable();
    while let Some(word) = words.next() {
        let next = words.peek().copied().unwrap_or("");
        let names_item = match word {
            "fn" => true,
            "const" | "static" => top_level && next.ends_with(':'),
            _ => false,
        };
        if names_item {
            return next
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .next();
        }
        if !matches!(word, "const" | "async" | "unsafe" | "extern" | "\"C\"")
            && !word.starts_with("pub")
            && !word.ends_with(')')
        {
            return None;
        }
    }
    None
}

/// The item around each `prim::NUM` use of `text` that is not test-only code.
fn uses_in(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    // Indentation and name of the items around the line, as rustfmt lays them out.
    let mut items: Vec<(usize, &str)> = Vec::new();
    let mut depth: i64 = 0;
    let mut test_depth: Option<i64> = None;
    let mut pending = false;
    for line in text.lines() {
        // The code of the line, without a trailing comment.
        let code = line.split(" //").next().unwrap().trim_end();
        let s = code.trim_start();
        if s.starts_with("//") {
            continue;
        }
        let indent = code.len() - s.len();
        if let Some(name) = item_name(code) {
            items.retain(|&(i, _)| i < indent);
            items.push((indent, name));
        }
        if s.starts_with("#[cfg(test)]") || s.starts_with("#[test]") {
            pending = true;
        }
        if !pending && test_depth.is_none() && s.contains("prim::NUM") {
            out.push(items.last().map_or("", |&(_, name)| name).to_string());
        }
        // The attribute covers one statement: `mod x;`, a call.
        if pending && s.ends_with(';') && !s.contains('{') {
            pending = false;
        }
        if pending && s.contains('{') && test_depth.is_none() {
            test_depth = Some(depth);
            pending = false;
        }
        depth += s.matches('{').count() as i64 - s.matches('}').count() as i64;
        if test_depth.is_some_and(|d| depth <= d) {
            test_depth = None;
        }
        if s == "}" {
            items.retain(|&(i, _)| i < indent);
        }
    }
    out
}

/// `prim::NUM` uses of the crate outside test code, per `file:function`.
fn source_counts(root: &Path) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path: PathBuf = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            if !name.ends_with(".rs")
                || name == "tests.rs"
                || name.ends_with("_tests.rs")
                || name.ends_with("_test.rs")
                || rel.split('/').any(|c| c == "tests")
            {
                continue;
            }
            for item in uses_in(&std::fs::read_to_string(&path).unwrap()) {
                *out.entry(format!("{rel}:{item}")).or_insert(0) += 1;
            }
        }
    }
    out
}

/// Rows of the audit table, per `file:function`.
fn table_counts(table: &str) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for line in table.lines() {
        let Some(rest) = line.strip_prefix("| `") else {
            continue;
        };
        let place = rest.split('`').next().unwrap();
        *out.entry(place.to_string()).or_insert(0) += 1;
    }
    out
}

#[test]
fn every_num_seed_has_an_audit_row() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let table = std::fs::read_to_string(crate_dir.join("NUM_SEEDS.md")).unwrap();
    let rows = table_counts(&table);
    let uses = source_counts(&crate_dir.join("src"));
    assert_eq!(
        uses, rows,
        "prim::NUM uses (left) and NUM_SEEDS.md rows (right) differ: audit the new seed, cite its runtime producer, and add its row"
    );
}

/// A test-only statement hides itself and nothing after it.
#[test]
fn test_only_code_is_not_counted_and_the_code_after_it_is() {
    let source = "\
const WORD: u16 = prim::NUM;
fn outer() {
    #[cfg(test)]
    probe(prim::NUM); // prim::NUM, a trailing comment
    #[cfg(not(test))]
    publish();
    fn inner() {
        seed(prim::NUM);
    }
    for id in ids {
        seed(prim::NUM);
    }
}
#[cfg(test)]
mod tests {
    fn helper() {
        seed(prim::NUM);
    }
}
#[test]
fn case() {
    seed(prim::NUM);
}
pub(crate) fn last() {
    seed(prim::NUM); // {
}
";
    assert_eq!(uses_in(source), ["WORD", "inner", "outer", "last"]);
}

/// Every seed row cites a producer (no empty or placeholder citations).
#[test]
fn every_seed_row_cites_a_producer() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let table = std::fs::read_to_string(crate_dir.join("NUM_SEEDS.md")).unwrap();
    for line in table.lines().filter(|l| l.starts_with("| `")) {
        let cols: Vec<&str> = line.split(" | ").collect();
        assert!(cols.len() >= 3, "malformed row: {line}");
        let cit = cols[2].trim_end_matches(" |").trim();
        assert!(cit.len() > 12, "row without a citation: {line}");
    }
}
