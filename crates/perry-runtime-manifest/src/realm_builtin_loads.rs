//! Runtime result sources shared by genuine CommonJS loaders, and namespace
//! property reads that take a property from one of those callable objects.
use super::{rust_tokens, Token};
use std::fmt::Write;
use std::path::Path;

fn literal<'a>(token: &'a Token<'_>) -> Result<&'a str, String> {
    token
        .string
        .as_deref()
        .ok_or_else(|| format!("expected literal, found {}", token.text))
}

fn at(tokens: &[Token<'_>], words: &[&str]) -> bool {
    tokens.len() >= words.len() && tokens.iter().zip(words).all(|(t, s)| t.text == *s)
}

/// Copy a pure runtime selector into the compiler table. Keep its actual
/// predicates, guards and order, including scheme-only builtin recognition.
fn item(source: &str, keyword: &str, name: &str) -> Result<String, String> {
    let ts = rust_tokens(source)?;
    let start = ts
        .windows(2)
        .position(|w| w[0].text == keyword && w[1].text == name)
        .ok_or_else(|| format!("missing runtime {keyword} {name}"))?;
    let end = if keyword == "const" {
        (start..ts.len()).find(|&i| ts[i].text == ";")
    } else {
        let open = (start..ts.len())
            .find(|&i| ts[i].text == "{")
            .ok_or("missing body")?;
        let mut depth = 0;
        (open..ts.len()).find(|&i| {
            match ts[i].text {
                "{" => depth += 1,
                "}" => depth -= 1,
                _ => {}
            }
            depth == 0
        })
    }
    .ok_or_else(|| format!("incomplete runtime {keyword} {name}"))?;
    Ok(source[ts[start].start..ts[end].end].to_owned())
}

pub fn emit(root: &Path) -> Result<String, String> {
    let source = std::fs::read_to_string(root.join("object/native_module/cjs_default.rs"))
        .map_err(|e| e.to_string())?;
    let tokens = rust_tokens(&source)?;
    let mut out = String::from("pub static CJS_CALLABLES: &[(&str, &str)] = &[\n");
    let mut fixed_namespaces = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        if t.text == "assert_cjs_export_value" {
            let at = (0..i)
                .rev()
                .find(|&j| tokens[j].text == "=>")
                .ok_or("missing assert selector")?;
            let helpers =
                std::fs::read_to_string(root.join("object/native_module/callable_exports.rs"))
                    .map_err(|e| e.to_string())?;
            let body = item(&helpers, "fn", "assert_cjs_export_value")?;
            let ts = rust_tokens(&body)?;
            let pos = ts
                .iter()
                .position(|t| t.text == "bound_native_callable_export_value")
                .ok_or("missing assert callable")?;
            let member = literal(&ts[pos + 4])?;
            let mut j = at - 1;
            loop {
                let module = literal(&tokens[j])?;
                writeln!(out, "    ({module:?}, {member:?}),").unwrap();
                if j < 2 || tokens[j - 1].text != "|" {
                    break;
                }
                j -= 2;
            }
        }
        if t.text == "js_create_native_module_namespace"
            && i >= 4
            && at(&tokens[i - 3..], &["=>", "Some", "("])
        {
            fixed_namespaces.push((
                literal(&tokens[i - 4])?.to_owned(),
                literal(&tokens[i + 2])?.to_owned(),
            ));
        }
        if t.text == "cluster_default_value_installed" {
            let arm = (0..i)
                .rev()
                .find(|&j| tokens[j].text == "=>")
                .ok_or("missing cluster selector")?;
            let source =
                std::fs::read_to_string(root.join("cluster.rs")).map_err(|e| e.to_string())?;
            let body = item(&source, "fn", "cluster_default_value")?;
            let ts = rust_tokens(&body)?;
            let pos = ts
                .iter()
                .position(|t| t.text == "js_create_native_module_namespace")
                .ok_or("missing cluster result source")?;
            fixed_namespaces.push((
                literal(&tokens[arm - 1])?.to_owned(),
                literal(&ts[pos + 2])?.to_owned(),
            ));
        }
        if t.text == "bound_native_callable_export_value" {
            if i < 4 || !at(&tokens[i - 3..], &["=>", "Some", "("]) {
                return Err("unrecognised CJS callable return".into());
            }
            let module = literal(&tokens[i - 4])?;
            let holder = literal(&tokens[i + 2])?;
            let member = literal(&tokens[i + 4])?;
            if module != holder {
                return Err(format!("CJS export {module} is from {holder}"));
            }
            writeln!(out, "    ({module:?}, {member:?}),").unwrap();
        }
    }
    out.push_str("];\n");
    writeln!(
        out,
        "pub static CJS_FIXED_NAMESPACES: &[(&str, &str)] = &{fixed_namespaces:?};"
    )
    .unwrap();
    let source = std::fs::read_to_string(root.join("object/native_module/constants.rs"))
        .map_err(|e| e.to_string())?;
    let tokens = rust_tokens(&source)?;
    out.push_str("pub static NAMESPACE_FORWARDS: &[(&str, &str, &str, &str, &str)] = &[\n");
    for (i, t) in tokens.iter().enumerate() {
        if t.text != "closure_get_dynamic_prop" {
            continue;
        }
        let guard = (0..i)
            .rev()
            .find(|&j| at(&tokens[j..], &["if", "module_name", "=="]))
            .ok_or("namespace property read lacks module guard")?;
        if !at(&tokens[guard + 4..], &["&&", "property", "=="]) {
            return Err("namespace property read lacks property guard".into());
        }
        let ctor = (guard..i)
            .find(|&j| tokens[j].text == "bound_native_callable_export_value")
            .ok_or("namespace property read lacks constructor")?;
        let from = literal(&tokens[guard + 3])?;
        let prop = literal(&tokens[guard + 7])?;
        let module = literal(&tokens[ctor + 2])?;
        let member = literal(&tokens[ctor + 4])?;
        let slot = literal(&tokens[i + 4])?;
        writeln!(
            out,
            "    ({from:?}, {prop:?}, {module:?}, {member:?}, {slot:?}),"
        )
        .unwrap();
    }
    out.push_str("];\n");
    let process = std::fs::read_to_string(root.join("process.rs")).map_err(|e| e.to_string())?;
    for (kind, name) in [
        ("const", "MODULE_BUILTIN_MODULES"),
        ("const", "PERRY_BUILTIN_MODULE_EXTENSIONS"),
        ("fn", "supported_builtin_module_name"),
        ("fn", "builtin_submodule_key"),
    ] {
        writeln!(out, "pub {}", item(&process, kind, name)?).unwrap();
    }
    let registry =
        std::fs::read_to_string(root.join("node_submodules/mod.rs")).map_err(|e| e.to_string())?;
    writeln!(
        out,
        "pub {}",
        item(&registry, "fn", "submodule_has_default_object")?
    )
    .unwrap();
    let names = std::fs::read_to_string(root.join("object/native_module/name_tables.rs"))
        .map_err(|e| e.to_string())?;
    writeln!(
        out,
        "pub {}",
        item(&names, "fn", "should_cache_native_module_namespace")?
    )
    .unwrap();
    let source =
        std::fs::read_to_string(root.join("object/native_module.rs")).map_err(|e| e.to_string())?;
    let normalize = item(&source, "fn", "normalize_native_module_alias")?;
    // The target selects the path aliases. Generate both matches on the
    // build host, then let the compiler's target selection choose between them.
    for (suffix, windows) in [("windows", true), ("posix", false)] {
        let ts = rust_tokens(&normalize)?;
        let mut skip_next = false;
        let mut start = 0;
        let mut projected = String::new();
        let mut i = 0;
        while i < ts.len() {
            if at(&ts[i..], &["#", "[", "cfg", "("]) {
                let end = (i..ts.len())
                    .find(|&j| ts[j].text == "]")
                    .ok_or("unfinished target guard")?;
                let cfg: Vec<_> = ts[i + 4..end - 1].iter().map(|t| t.text).collect();
                skip_next = match cfg.as_slice() {
                    ["windows"] => !windows,
                    ["not", "(", "windows", ")"] => windows,
                    _ => return Err(format!("unknown namespace target guard {cfg:?}")),
                };
                projected.push_str(&normalize[start..ts[i].start]);
                i = end;
                start = ts[i].end;
            } else if skip_next && ts[i].text == "," {
                start = ts[i].end;
                skip_next = false;
            }
            i += 1;
        }
        projected.push_str(&normalize[start..]);
        let name = format!("normalize_native_module_alias_{suffix}");
        let projected = projected
            .replace(
                "fn normalize_native_module_alias(",
                &format!("pub fn {name}("),
            )
            .replace(
                "crate::node_submodules::emit_sys_deprecation_warning_once();",
                "",
            );
        writeln!(out, "{projected}").unwrap();
    }
    Ok(out)
}
