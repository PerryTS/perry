//! Extract the data and singleton closures built by the structured stack
//! factory. An unrecognised statement fails compiler table generation.

use super::{Token, info, tokens};
use std::collections::BTreeMap;
use std::fmt::Write;

fn body<'a, 's>(ts: &'a [Token<'s>], name: &str) -> Result<&'a [Token<'s>], String> {
    let at = ts
        .windows(2)
        .position(|w| w[0].text == "fn" && w[1].text == name)
        .ok_or_else(|| format!("missing function {name}"))?;
    let open = at
        + ts[at..]
            .iter()
            .position(|t| t.text == "{")
            .ok_or("missing body")?;
    let mut depth = 1;
    for (i, t) in ts.iter().enumerate().skip(open + 1) {
        match t.text {
            "{" => depth += 1,
            "}" => {
                depth -= 1;
                if depth == 0 {
                    return Ok(&ts[open + 1..i]);
                }
            }
            _ => {}
        }
    }
    Err(format!("unterminated {name} body"))
}

fn singleton_fn<'s>(binding: &[Token<'s>]) -> Result<&'s str, String> {
    let text = info::text(binding);
    let name = text
        .strip_prefix("crate::fn_info!(")
        .and_then(|s| s.strip_suffix(",0;with_declared(0))"))
        .ok_or("unexpected stack method function info")?;
    binding
        .iter()
        .find(|t| t.text == name)
        .map(|t| t.text)
        .ok_or_else(|| format!("invalid function info body {name}"))
}

fn result(ts: &[Token<'_>]) -> Result<String, String> {
    let s = info::text(ts);
    if let Some(tag) = s
        .strip_prefix("f64::from_bits(crate::value::TAG_")
        .and_then(|s| s.strip_suffix(')'))
    {
        let variant = match tag {
            "UNDEFINED" => "Undefined",
            "NULL" => "Null",
            "TRUE" => "Bool(true)",
            "FALSE" => "Bool(false)",
            _ => return Err(format!("unrecognised immediate {tag}")),
        };
        return Ok(variant.into());
    }
    if let Ok(number) = s.parse::<f64>() {
        return Ok(format!("Number({number:?})"));
    }
    let literal = ts
        .iter()
        .find_map(|t| t.string.as_ref())
        .ok_or("stack method does not return a constant")?;
    if !literal.is_ascii()
        || literal.contains(['"', '\\'])
        || s != format!(
            "lets=js_string_from_bytes(b{literal:?}.as_ptr(),{});crate::value::js_nanbox_string(sasi64)",
            literal.len()
        )
    {
        return Err(format!("unrecognised stack string expression {s}"));
    }
    Ok(format!("String({literal:?})"))
}

/// The compiler's method table is generated from every assignment in the
/// factory. Multiple keys can hold the same permanent closure.
pub fn compiler_table(source: &str) -> Result<String, String> {
    let ts = tokens(source)?;
    let factory = body(&ts, "make_call_site")?;
    let mut bindings = BTreeMap::new();
    let mut methods = Vec::new();
    let statements = info::split(factory, ";");
    let (birth, rest) = statements.split_first().ok_or("empty stack factory")?;
    if !info::text(birth).starts_with("letobj=crate::object::js_object_alloc(0,") {
        return Err("unrecognised stack frame allocation".into());
    }
    let (ret, assignments) = rest.split_last().ok_or("missing stack factory result")?;
    if info::text(ret) != "crate::value::js_nanbox_pointer(objasi64)" {
        return Err("unrecognised stack frame result".into());
    }
    for stmt in assignments {
        if stmt.len() >= 4 && stmt[0].text == "let" && stmt[2].text == "=" {
            bindings.insert(stmt[1].text, singleton_fn(&stmt[3..])?);
            continue;
        }
        if stmt.first().map(|t| t.text) != Some("attach_call_site_method")
            || stmt.get(1).map(|t| t.text) != Some("(")
            || stmt.last().map(|t| t.text) != Some(")")
        {
            return Err(format!(
                "unrecognised stack property assignment {}",
                info::text(stmt)
            ));
        }
        let args = info::split(&stmt[2..stmt.len() - 1], ",");
        let [obj, key, fp] = args.as_slice() else {
            return Err("invalid stack method arguments".into());
        };
        if info::text(obj) != "obj" || key.len() != 1 {
            return Err("invalid stack method holder or key".into());
        }
        let name = key[0].string.as_ref().ok_or("stack key is not a literal")?;
        let f = if fp.len() == 1 {
            *bindings
                .get(fp[0].text)
                .ok_or("unbound stack method info")?
        } else {
            singleton_fn(fp)?
        };
        methods.push((name, f, result(body(&ts, f)?)?));
    }
    let mut output =
        "pub static STACK_FRAME_METHODS: &[(&str, &str, StackMethodResult)] = &[\n".to_string();
    for (key, f, value) in methods {
        writeln!(output, "    ({key:?}, {f:?}, StackMethodResult::{value}),").unwrap();
    }
    output.push_str("];\n");
    Ok(output)
}
