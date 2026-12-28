//! The identity audit (VR-0): a realm-declared body whose
//! source compares values by identity must say so (`identity(slot)`).
//!
//! A **precision test**, not the soundness argument. It reads the runtime's
//! Rust source by name: a declared body and the functions it calls, up to
//! [`DEPTH`] hops, matched by function name (no type resolution, no trait or
//! pointer calls). A comparison that is further away, or behind an indirect
//! call, is not seen. Soundness rests on default-deny: a slot no declaration
//! names is never a value-record boundary, and a native with no declaration
//! is unknown code.
use crate::realm_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

mod macros;

/// The runtime's identity comparisons: SameValueZero, IsStrictlyEqual,
/// IsLooselyEqual (`value/equality.rs`) and the Map/Set key lookup.
pub(crate) const IDENTITY_FNS: &[&str] = &[
    "js_jsvalue_same_value_zero",
    "js_jsvalue_equals",
    "js_jsvalue_loose_equals",
    "find_key_index",
    "js_map_find_key_index",
];

/// Hops from a declared body through the functions it names.
pub(crate) const DEPTH: usize = 3;

/// Every `fn name` of the sources, and of the source their `macro_rules!`
/// invocations expand to (`macros::expansions`: `url_getter!(get_href, ..)`
/// defines `get_href`): name -> bodies (one per definition). A method (its
/// signature takes `self`) is under `.name`, a free function under `name`.
pub(crate) fn fn_bodies(files: &[String]) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let expanded = macros::expansions(files);
    for text in files.iter().chain(&expanded) {
        let b = text.as_bytes();
        let mut at = 0;
        while let Some(i) = text[at..].find("fn ") {
            let start = at + i;
            at = start + 3;
            if start > 0 && (b[start - 1].is_ascii_alphanumeric() || b[start - 1] == b'_') {
                continue;
            }
            let name: String = text[at..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if name.is_empty() {
                continue;
            }
            // Neither the semicolon nor a const block inside [T; N] ends a signature.
            let mut brackets = 0usize;
            let boundary = b[at..].iter().position(|byte| {
                match byte {
                    b'[' => brackets += 1,
                    b']' => brackets = brackets.saturating_sub(1),
                    b'{' | b';' if brackets == 0 => return true,
                    _ => {}
                }
                false
            });
            let Some(open) = boundary.map(|k| at + k) else {
                break;
            };
            if b[open] == b';' {
                continue;
            }
            let mut depth = 0usize;
            let mut end = open;
            for (k, &c) in b[open..].iter().enumerate() {
                match c {
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = open + k;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if end > open {
                let key = if takes_self(&text[at..open]) {
                    format!(".{name}")
                } else {
                    name
                };
                out.entry(key)
                    .or_default()
                    .push(text[open..=end].to_string());
            }
        }
    }
    // A thunk a macro defines (`thunk_macro!(name, crate::array::engine)`):
    // its body calls what the invocation names after the thunk's name.
    for text in files {
        let mut at = 0;
        while let Some(i) = text[at..].find("!(") {
            let open = at + i + 1;
            at = open + 1;
            let Some(close) = text[open..].find(')').map(|k| open + k) else {
                break;
            };
            let inner = &text[open + 1..close];
            let mut words = inner
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .filter(|w| !w.is_empty());
            let Some(name) = words.next() else { continue };
            if !name.contains('_') || inner.contains('"') {
                continue;
            }
            let body: String = words.map(|w| format!("::{w}() ")).collect();
            out.entry(name.to_string()).or_default().push(body);
        }
    }
    out
}

/// Whether a signature has a receiver: the word `self`, but not a path
/// (`self::Kind`).
fn takes_self(signature: &str) -> bool {
    signature.match_indices("self").any(|(at, word)| {
        let after = &signature[at + word.len()..];
        !signature[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            && !after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            && !after.starts_with("::")
    })
}

/// The definitions a callee of [`callees`] can name: a method for `.name`, a
/// free function for `name`, either for `::name`.
fn definitions<'a>(
    fns: &'a BTreeMap<String, Vec<String>>,
    callee: &str,
) -> impl Iterator<Item = &'a [String]> {
    let name = callee.trim_start_matches([':', '.']);
    let free = (!callee.starts_with('.')).then(|| name.to_string());
    let method = callee.starts_with([':', '.']).then(|| format!(".{name}"));
    [free, method]
        .into_iter()
        .flatten()
        .filter_map(|key| fns.get(&key).map(Vec::as_slice))
}

/// The functions a body calls, as `.name` (`x.name(`), `::name`
/// (`path::name(`) or `name` (`name(`), outside its
/// comments and string literals (`// for(cur=raw; !LEAF.includes(cur);`
/// calls nothing). A closure the body binds (`let search = |..|`) hides the
/// function of that name; what the closure calls is in the body itself.
fn callees(body: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut closures = BTreeSet::new();
    let b = body.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i..].starts_with(b"//") {
            i += body[i..].find('\n').unwrap_or(b.len() - i);
        } else if b[i..].starts_with(b"/*") {
            i += body[i + 2..].find("*/").map_or(b.len() - i, |k| k + 4);
        } else if b[i] == b'"' {
            i += 1;
            while i < b.len() && b[i] != b'"' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i += 1;
        } else if b[i] == b'\'' && b.get(i + 2) == Some(&b'\'') {
            // A char literal (`'"'`); a lifetime reads on as a word.
            i += 3;
        } else if b[i].is_ascii_alphabetic() || b[i] == b'_' {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            if b.get(i) == Some(&b'(') {
                let kind = if body[..s].ends_with("::") {
                    "::"
                } else if body[..s].ends_with('.') && !body[..s].ends_with("..") {
                    "."
                } else {
                    ""
                };
                out.insert(format!("{kind}{}", &body[s..i]));
            } else if b[..s].ends_with(b"let ")
                && (b[i..].starts_with(b" = |") || b[i..].starts_with(b" = move |"))
            {
                closures.insert(body[s..i].to_string());
            }
        } else {
            i += 1;
        }
    }
    &out - &closures
}

/// The identity comparison `body` reaches within `DEPTH` hops, by name.
pub(crate) fn reaches_identity(
    fns: &BTreeMap<String, Vec<String>>,
    body: &str,
) -> Option<Vec<String>> {
    reaches_identity_from(fns, body, fns.get(body).map_or(&[][..], Vec::as_slice))
}

/// [`reaches_identity`] from the body's own definitions `defs` (those of
/// the file that declares it, where that file defines it: another crate's
/// `fn data` is not `getter!(data, ..)`'s).
pub(crate) fn reaches_identity_from<'a>(
    fns: &'a BTreeMap<String, Vec<String>>,
    body: &str,
    defs: &'a [String],
) -> Option<Vec<String>> {
    let mut seen: BTreeSet<String> = BTreeSet::from([body.to_string()]);
    let mut frontier: Vec<(&'a [String], Vec<String>)> = vec![(defs, Vec::new())];
    for _ in 0..=DEPTH {
        let mut next = Vec::new();
        for (defs, path) in frontier {
            for def in defs {
                for c in callees(def) {
                    let name = c.trim_start_matches([':', '.']);
                    let mut p = path.clone();
                    p.push(name.to_string());
                    if IDENTITY_FNS.contains(&name) {
                        return Some(p);
                    }
                    if seen.insert(c.clone()) {
                        next.extend(definitions(fns, &c).map(|d| (d, p.clone())));
                    }
                }
            }
        }
        frontier = next;
    }
    None
}

/// Rust source files under `root`.
pub(crate) fn read_sources(root: &Path, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    let mut paths: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            read_sources(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            if let Ok(t) = std::fs::read_to_string(&p) {
                out.push(t);
            }
        }
    }
}

/// The last path segment of a declaration's body (`body` or, for an
/// effects-only block, `effects_body`).
pub(crate) fn body_name(d: &Value) -> Option<String> {
    let body = d
        .get("effects_body")
        .or_else(|| d.get("body"))
        .and_then(Value::string)?;
    let body = body.strip_prefix("source:").unwrap_or(body);
    Some(body.rsplit("::").next().unwrap_or(body).to_string())
}

pub(crate) fn declares_identity(d: &Value) -> bool {
    fn declares(block: &[Value]) -> bool {
        block.iter().any(|e| {
            e.get("identity").is_some()
                || e.get("same_object").is_some()
                || e.get("strict_equal").is_some()
                || e.get("choose").and_then(Value::array).is_some_and(declares)
                || e.get("when")
                    .and_then(|arm| arm.get("effects"))
                    .and_then(Value::array)
                    .is_some_and(declares)
        })
    }
    d.get("effects")
        .and_then(Value::array)
        .is_some_and(declares)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn array_lengths_do_not_terminate_signatures() {
        let bodies = fn_bodies(&["
            fn declared(args: [u8; 4]);
            fn defined(args: [[f64; 6]; 2]) -> [u8; { 1 + 1 }] { read(args) }
        "
        .into()]);
        assert!(!bodies.contains_key("declared"));
        assert_eq!(bodies["defined"], ["{ read(args) }"]);
    }

    fn crates_root() -> std::path::PathBuf {
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/..")).to_path_buf()
    }

    fn runtime() -> (Vec<Value>, BTreeMap<String, Vec<String>>) {
        let src = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../perry-runtime/src"));
        let manifest = crate::realm_source::read(src).unwrap();
        let ds = manifest
            .get("declarations")
            .and_then(Value::array)
            .unwrap()
            .to_vec();
        // The sources of every crate a declaration comes from (its
        // `source`: `perry-ext-net/src/classes_prototype.rs`), where its
        // body is defined.
        let crates: BTreeSet<&str> = ds
            .iter()
            .filter_map(|d| d.get("source").and_then(Value::string))
            .filter_map(|s| s.split('/').next())
            .chain(["perry-runtime", "perry-stdlib"])
            .collect();
        let mut files = Vec::new();
        for c in crates {
            read_sources(&src.join("../..").join(c).join("src"), &mut files);
        }
        (ds, fn_bodies(&files))
    }

    /// Every declared body that compares by identity within `DEPTH` hops
    /// declares `identity(slot)`; every declared body is found (the audit
    /// is not vacuous).
    #[test]
    fn declared_bodies_that_compare_by_identity_declare_it() {
        let (ds, fns) = runtime();
        let mut missing = Vec::new();
        let mut found = Vec::new();
        let mut unresolved = Vec::new();
        let declared: Vec<&Value> = ds.iter().filter(|d| d.get("effects").is_some()).collect();
        assert!(declared.len() > 100, "the audit sees the declarations");
        for d in declared {
            let name = d.get("name").and_then(Value::string).unwrap_or("?");
            let body = body_name(d).unwrap_or_default();
            if !fns.contains_key(&body) {
                unresolved.push(format!("{name} ({body})"));
                continue;
            }
            // The declaring file's own definition of the body, if it has one.
            let own = d
                .get("source")
                .and_then(Value::string)
                .and_then(|s| std::fs::read_to_string(crates_root().join(s)).ok())
                .map(|text| fn_bodies(&[text]))
                .and_then(|mut local| local.remove(&body));
            let defs = own.as_deref().unwrap_or(&fns[&body]);
            if let Some(path) = reaches_identity_from(&fns, &body, defs) {
                found.push(name.to_string());
                if !declares_identity(d) {
                    missing.push(format!("{name}: {body} -> {}", path.join(" -> ")));
                }
            }
        }
        assert!(unresolved.is_empty(), "bodies not found: {unresolved:?}");
        assert!(
            missing.is_empty(),
            "declare identity(slot) on the compared slots: {missing:?}"
        );
        // Positive control: the two declared searches are seen comparing.
        for n in ["Array.prototype.includes", "Array.prototype.indexOf"] {
            assert!(
                found.iter().any(|f| f == n),
                "{n} reaches an identity comparison"
            );
        }
    }

    /// The scan follows calls by name and macro-made thunks, and finds no
    /// comparison where none is (negative control).
    #[test]
    fn the_scan_follows_named_calls_and_macro_thunks() {
        let files = vec![
            "fn engine(a: f64, b: f64) -> bool { helper(a, b) }\n\
             fn helper(a: f64, b: f64) -> bool { js_jsvalue_equals(a, b) != 0 }\n\
             fn reader(a: f64) -> f64 { other(a) }\n\
             fn other(a: f64) -> f64 { a }\n\
             search_thunk!(the_search_thunk, crate::array::engine);\n\
             search_thunk!(the_read_thunk, crate::array::reader);\n"
                .to_string(),
        ];
        let fns = fn_bodies(&files);
        assert_eq!(
            reaches_identity(&fns, "the_search_thunk"),
            Some(vec![
                "engine".to_string(),
                "helper".to_string(),
                "js_jsvalue_equals".to_string()
            ])
        );
        assert_eq!(reaches_identity(&fns, "the_read_thunk"), None);
        assert_eq!(reaches_identity(&fns, "reader"), None);
    }

    /// A call of a closure the body binds is not a call of the function with
    /// that name; what the closure itself calls is still followed.
    #[test]
    fn a_local_closure_hides_the_function_of_its_name() {
        let files = vec![
            "fn search(a: f64) -> bool { js_jsvalue_equals(a, a) != 0 }\n\
             fn hides(a: f64) -> bool { let search = |x| x > 0.0; search(a) }\n\
             fn hides_moved(a: f64) -> bool { let search = move |x| x > a; search(a) }\n\
             fn calls(a: f64) -> bool { let found = search(a); found }\n\
             fn inside(a: f64) -> bool { let probe = |x| search(x); probe(a) }\n"
                .to_string(),
        ];
        let fns = fn_bodies(&files);
        for local in ["hides", "hides_moved"] {
            assert_eq!(reaches_identity(&fns, local), None, "{local}");
        }
        for reaching in ["calls", "inside"] {
            assert!(reaches_identity(&fns, reaching).is_some(), "{reaching}");
        }
    }

    /// `x.get(..)` calls a method and `get(..)` a free function; a path can
    /// name either.
    #[test]
    fn a_method_call_and_a_free_call_reach_their_own_kind() {
        let files = vec![
            "fn get(a: f64) -> bool { js_jsvalue_equals(a, a) != 0 }\n\
             fn same(&self, a: f64) -> bool { js_jsvalue_equals(a, a) != 0 }\n\
             fn dotted_free(v: &Bag) -> bool { v.get(0) }\n\
             fn bare_method(a: f64) -> bool { same(a) }\n\
             fn bare_free(a: f64) -> bool { get(a) }\n\
             fn range_to_free(a: f64) -> bool { (0..get(a)).is_empty() }\n\
             fn dotted_method(v: &Bag) -> bool { v.same(0.0) }\n\
             fn path_to_free(a: f64) -> bool { bag::get(a) }\n\
             fn path_to_method(v: &Bag) -> bool { Bag::same(v, 0.0) }\n"
                .to_string(),
        ];
        let fns = fn_bodies(&files);
        for other_kind in ["dotted_free", "bare_method"] {
            assert_eq!(reaches_identity(&fns, other_kind), None, "{other_kind}");
        }
        for reaching in [
            "bare_free",
            "range_to_free",
            "dotted_method",
            "path_to_free",
            "path_to_method",
        ] {
            assert!(reaches_identity(&fns, reaching).is_some(), "{reaching}");
        }
    }
}
