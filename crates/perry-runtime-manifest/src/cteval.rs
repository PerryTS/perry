//! Compile-time evaluation (CTEVAL) sandbox declarations, read from the
//! runtime source.
//!
//! A runtime entry a module init may call while the compiler runs that init at
//! build time carries a `cteval!(<class>);` declaration directly above its
//! `extern "C"` fn, or is named by a `cteval!(<class>: js_a, js_b);` declaration
//! in the file whose macro invocation generates it. The declaration is the
//! authority: the compiler's list is derived from it (perry-realm-table
//! build.rs), and an entry with no declaration trips.

use std::path::Path;

/// What an allowed entry does when a compile-time init calls it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    /// A value of its operands and fresh cells.
    Pure,
    /// Registers static per-module data the attached program registers again,
    /// unchanged.
    Static,
    /// Reaches realm natives by value: allowed because the runner link wraps
    /// it (`--wrap`) with the runtime's dispatch gate (runtime `cteval.rs`,
    /// `__wrap_<entry>`), which trips the module unless the native it
    /// resolves is a compiled function or a builtin declared pure.
    Dispatch,
}

impl Class {
    fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "pure" => Self::Pure,
            "static" => Self::Static,
            "dispatch" => Self::Dispatch,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Pure => "Pure",
            Self::Static => "Static",
            Self::Dispatch => "Dispatch",
        }
    }
}

/// One declared entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    pub symbol: String,
    pub class: Class,
    pub source: String,
    pub line: usize,
}

const MARK: &str = "cteval!(";

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Skips whitespace, line comments and (nested, multi-line) attributes.
fn skip_attributes(s: &str) -> &str {
    let mut s = s;
    loop {
        let t = s.trim_start();
        if let Some(rest) = t.strip_prefix("//") {
            s = rest.split_once('\n').map_or("", |(_, r)| r);
        } else if t.starts_with("#[") {
            let mut depth = 0usize;
            let mut end = t.len();
            for (i, c) in t.char_indices() {
                match c {
                    '[' => depth += 1,
                    ']' => {
                        depth -= 1;
                        if depth == 0 {
                            end = i + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            s = &t[end..];
        } else {
            return t;
        }
    }
}

/// The C entry a `cteval!(class);` declaration sits directly above: only
/// attributes, comments and the qualifiers of an `extern "C"` fn between.
fn entry_below(after: &str) -> Result<&str, String> {
    let mut s = skip_attributes(after);
    let attributes = &after[..after.len() - s.len()];
    if let Some(rest) = s.strip_prefix("pub") {
        s = rest.trim_start();
        if s.starts_with('(') {
            s = s
                .split_once(')')
                .map(|(_, r)| r.trim_start())
                .ok_or("unclosed pub(..)")?;
        }
    }
    if let Some(rest) = s.strip_prefix("unsafe ") {
        s = rest.trim_start();
    }
    // Runtime data compiled code reads directly (a `no_mangle` static).
    if let Some(rest) = s.strip_prefix("static ") {
        // Only an exported symbol is one compiled code can name.
        if !attributes.contains("no_mangle") {
            return Err("a declared static must be #[no_mangle]".into());
        }
        let rest = rest.trim_start();
        let end = rest
            .bytes()
            .position(|b| !is_ident(b))
            .unwrap_or(rest.len());
        if end == 0 {
            return Err("static without a name".into());
        }
        return Ok(&rest[..end]);
    }
    let s = s
        .strip_prefix("extern \"C\" ")
        .or_else(|| s.strip_prefix("extern \"C-unwind\" "))
        .ok_or("the declaration must sit directly above an extern \"C\" fn or a static")?
        .trim_start();
    let s = s
        .strip_prefix("fn ")
        .ok_or("the declaration must sit directly above an extern \"C\" fn or a static")?;
    let end = s.bytes().position(|b| !is_ident(b)).unwrap_or(s.len());
    if end == 0 {
        return Err("extern \"C\" fn without a name".into());
    }
    Ok(&s[..end])
}

/// The declarations of one runtime source file.
pub fn parse(source: &str, path: &str) -> Result<Vec<Declaration>, String> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = source[from..].find(MARK).map(|i| i + from) {
        from = at + MARK.len();
        let line_start = source[..at].rfind('\n').map_or(0, |i| i + 1);
        let prefix = source[line_start..at].trim_start();
        // Prose, the macro's own definition and its doc examples.
        if prefix.starts_with("//") || (at > 0 && is_ident(source.as_bytes()[at - 1])) {
            continue;
        }
        if !(prefix.is_empty() || prefix == "crate::" || prefix == "perry_runtime::") {
            continue;
        }
        let line = source[..at].bytes().filter(|&b| b == b'\n').count() + 1;
        let close = source[from..]
            .find(");")
            .map(|i| i + from)
            .ok_or_else(|| format!("{path}:{line}: unclosed cteval!"))?;
        let body = &source[from..close];
        let err = |why: &str| format!("{path}:{line}: cteval!({body}): {why}");
        let (class, names) = match body.split_once(':') {
            Some((c, names)) => (c.trim(), Some(names)),
            None => (body.trim(), None),
        };
        let class =
            Class::parse(class).ok_or_else(|| err("class must be pure, static or dispatch"))?;
        let mut push = |symbol: &str| {
            out.push(Declaration {
                symbol: symbol.to_owned(),
                class,
                source: path.to_owned(),
                line,
            })
        };
        match names {
            None => push(entry_below(&source[close + 2..]).map_err(|w| err(&w))?),
            Some(names) => {
                let names: Vec<&str> = names
                    .split(',')
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .collect();
                if names.is_empty() {
                    return Err(err("a list declaration names at least one entry"));
                }
                for name in names {
                    // A builtin function value, named by the realm path its
                    // `#[realm(..)]` attribute in this file declares: the
                    // runner's dispatch gate admits that native by value.
                    if name.contains('.') {
                        if class != Class::Pure {
                            return Err(err(&format!(
                                "the builtin `{name}` can only be declared pure"
                            )));
                        }
                        if !name.bytes().all(|b| is_ident(b) || b == b'.' || b == b'%') {
                            return Err(err(&format!("`{name}` is not a realm path")));
                        }
                        let declared = [
                            format!("realm({name},"),
                            format!("realm({name})"),
                            format!("realm(\"{name}\""),
                        ]
                        .iter()
                        .any(|attr| source.contains(attr.as_str()));
                        if !declared {
                            return Err(err(&format!(
                                "no `#[realm({name})]` builtin in this file"
                            )));
                        }
                        push(name);
                        continue;
                    }
                    if !name.bytes().all(is_ident) {
                        return Err(err(&format!("`{name}` is not an entry name")));
                    }
                    // The entry must be generated in this file: its name appears
                    // outside the declaration.
                    let elsewhere = source.match_indices(name).any(|(i, _)| {
                        let before = i.checked_sub(1).map(|j| source.as_bytes()[j]);
                        let after = source.as_bytes().get(i + name.len()).copied();
                        (i < at || i > close)
                            && !before.is_some_and(is_ident)
                            && !after.is_some_and(is_ident)
                    });
                    if !elsewhere {
                        return Err(err(&format!("`{name}` is not generated in this file")));
                    }
                    push(name);
                }
            }
        }
        from = close + 2;
    }
    Ok(out)
}

fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) -> std::io::Result<()> {
    let mut entries = std::fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out)?;
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
    Ok(())
}

/// Every declaration under `runtime_src`, one per symbol, sorted by symbol.
/// A symbol declared twice must carry one class (a cfg pair of one entry
/// declares it once per definition).
pub fn read(runtime_src: &Path) -> Result<Vec<Declaration>, String> {
    let mut files = Vec::new();
    rust_files(runtime_src, &mut files).map_err(|e| e.to_string())?;
    let mut all: Vec<Declaration> = Vec::new();
    for f in files {
        let source = std::fs::read_to_string(&f).map_err(|e| e.to_string())?;
        if !source.contains(MARK) {
            continue;
        }
        let rel = f
            .strip_prefix(runtime_src)
            .unwrap_or(&f)
            .to_string_lossy()
            .replace('\\', "/");
        all.extend(parse(&source, &rel)?);
    }
    all.sort_by(|a, b| a.symbol.cmp(&b.symbol));
    let mut out: Vec<Declaration> = Vec::new();
    for d in all {
        match out.last() {
            Some(last) if last.symbol == d.symbol => {
                if last.class != d.class {
                    return Err(format!(
                        "{}: declared {:?} at {}:{} and {:?} at {}:{}",
                        d.symbol, last.class, last.source, last.line, d.class, d.source, d.line
                    ));
                }
            }
            _ => out.push(d),
        }
    }
    Ok(out)
}

/// The derived compiler list: `CTEVAL_ENTRIES`, sorted by symbol.
pub fn table_rs(decls: &[Declaration]) -> String {
    let mut s = String::from(
        "/// Generated from the runtime's `cteval!` declarations (perry-runtime-manifest `cteval`).\n\
         pub static CTEVAL_ENTRIES: &[(&str, perry_runtime_manifest::cteval::Class)] = &[\n",
    );
    for d in decls {
        s.push_str(&format!(
            "    ({:?}, perry_runtime_manifest::cteval::Class::{}),\n",
            d.symbol,
            d.class.name()
        ));
    }
    s.push_str("];\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_declaration_binds_the_c_entry_below_it() {
        let src = "crate::cteval!(pure);\n/// doc\n#[unsafe(no_mangle)]\n#[cfg(any(\n a,\n b\n))]\npub unsafe extern \"C-unwind\" fn js_a(x: f64) {}\n";
        let d = parse(src, "a.rs").unwrap();
        assert_eq!(d.len(), 1);
        assert_eq!(
            (d[0].symbol.as_str(), d[0].class, d[0].line),
            ("js_a", Class::Pure, 1)
        );
    }

    #[test]
    fn a_declaration_above_anything_else_fails() {
        assert!(parse("crate::cteval!(pure);\nfn helper() {}\n", "a.rs").is_err());
        assert!(parse("crate::cteval!(pure);\nstatic X: u8 = 0;\n", "a.rs").is_err());
        assert!(
            parse(
                "crate::cteval!(sometimes);\npub extern \"C\" fn js_a() {}\n",
                "a.rs"
            )
            .is_err()
        );
    }

    #[test]
    fn a_list_names_entries_generated_in_the_file() {
        let src = "crate::cteval!(dispatch: js_b, js_c);\nentries! { js_b = 1, js_c = 2 }\n";
        let d = parse(src, "a.rs").unwrap();
        assert_eq!(
            d.iter().map(|d| d.symbol.as_str()).collect::<Vec<_>>(),
            ["js_b", "js_c"]
        );
        assert!(
            parse(
                "crate::cteval!(pure: js_missing);\nentries! { js_b = 1 }\n",
                "a.rs"
            )
            .is_err()
        );
    }

    /// A `dispatch` entry is allowed only because the runner link wraps it:
    /// the runtime's gate must define its `__wrap_`.
    #[test]
    fn every_dispatch_entry_has_its_gate() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../perry-runtime/src");
        let gate = std::fs::read_to_string(src.join("cteval_gate.rs")).unwrap();
        for d in read(&src)
            .unwrap()
            .iter()
            .filter(|d| d.class == Class::Dispatch)
        {
            assert!(
                gate.contains(&format!("/ __wrap_{} /", d.symbol)),
                "{} ({}:{}) is dispatch with no gate in cteval_gate.rs",
                d.symbol,
                d.source,
                d.line
            );
        }
    }

    #[test]
    fn a_builtin_is_declared_by_the_realm_path_of_its_attribute() {
        let src = "crate::cteval!(pure: Set.prototype.add, %TypedArray%.prototype.fill);\n\
                   fn_info!(#[realm(Set.prototype.add)] export a, 1);\n\
                   fn_info!(#[realm(\"%TypedArray%.prototype.fill\", spec = {})] export b, 3);\n";
        let d = parse(src, "a.rs").unwrap();
        assert_eq!(
            d.iter().map(|d| d.symbol.as_str()).collect::<Vec<_>>(),
            ["Set.prototype.add", "%TypedArray%.prototype.fill"]
        );
        // Not in this file, or not pure: refused.
        assert!(parse("crate::cteval!(pure: Map.prototype.set);\nfn_info!(#[realm(Set.prototype.add)] export a, 1);\n", "a.rs").is_err());
        assert!(parse("crate::cteval!(dispatch: Set.prototype.add);\nfn_info!(#[realm(Set.prototype.add)] export a, 1);\n", "a.rs").is_err());
    }

    #[test]
    fn prose_and_the_macro_definition_are_not_declarations() {
        let src = "/// `cteval!(pure);` above\nmacro_rules! cteval {\n ($($t:tt)*) => {};\n}\n";
        assert!(parse(src, "a.rs").unwrap().is_empty());
    }

    #[test]
    fn the_runtime_declarations_parse() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../perry-runtime/src");
        let d = read(&src).unwrap();
        assert!(
            d.iter()
                .any(|d| d.symbol == "js_set_add" && d.class == Class::Pure),
            "{d:?}"
        );
        assert!(d.iter().any(|d| d.symbol == "js_closure_call1"));
        assert!(!d.iter().any(|d| d.symbol == "js_date_now"));
    }

    #[test]
    fn a_declaration_above_a_no_mangle_static_names_the_static() {
        let src = "crate::cteval!(pure);\n/// Doc.\n#[unsafe(no_mangle)]\n#[thread_local]\npub(crate) static PERRY_STATE: Cell = Cell::new();\n";
        let d = parse(src, "s.rs").unwrap();
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].symbol, "PERRY_STATE");
        assert_eq!(d[0].class, Class::Pure);
    }
}
