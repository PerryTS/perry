//! Prototype allocations derive their header from the runtime layout they own.
use super::{birth, info, tokens, Token};
use crate::realm_json::Value;
use perry_abi::realm_header::{ObjectLayout, PrototypeMark};

fn descriptor(source: &str, name: &str) -> Result<Vec<String>, String> {
    let ts = tokens(source)?;
    for i in 0..ts.len().saturating_sub(4) {
        if ts[i].text == "runtime_layout" && ts[i + 1].text == "!" && ts[i + 3].text == name {
            let end = super::closing_paren(&ts, i + 2)?;
            let mut fields: Vec<_> = info::split(&ts[i + 3..end], ",")
                .into_iter()
                .map(info::text)
                .collect();
            if fields.get(1).is_some_and(|field| field == "untyped") {
                fields.remove(1);
            }
            // A trailing `chain_image = ROW` names the layout's chain image
            // row (descriptor data, not birth data).
            if fields
                .last()
                .is_some_and(|field| field.starts_with("chain_image="))
            {
                fields.pop();
            }
            return Ok(fields);
        }
    }
    Err(format!("missing prototype layout {name}"))
}

/// Expand a layout-born holder's members from its descriptor in declaration
/// order. The ordinary birth reader then derives its header and birth edges.
pub(super) fn accessor_members(
    expression: &[Token<'_>],
    layouts: &[Value],
) -> Result<String, String> {
    let allocation = info::text(expression);
    let path = allocation
        .strip_prefix("crate::object::layout_desc::alloc_layout_prototype(")
        .or_else(|| allocation.strip_prefix("crate::object::layout_desc::perry_alloc_layout("))
        .and_then(|args| args.strip_prefix("crate::object::runtime_layouts::"))
        .and_then(|path| path.split_once("::desc()"))
        .ok_or("members = layout requires a static layout allocator")?
        .0;
    let name = format!("%Layout:{path}%");
    let variants = layouts
        .iter()
        .find(|layout| layout.get("name").and_then(Value::string) == Some(&name))
        .and_then(|layout| layout.get("storage"))
        .and_then(|storage| storage.get("variants"))
        .and_then(Value::array)
        .ok_or_else(|| format!("missing {name}"))?;
    let keys = variants
        .first()
        .and_then(|v| v.get("keys"))
        .and_then(Value::array)
        .ok_or("missing layout key list")?;
    if variants
        .iter()
        .any(|v| v.get("keys").and_then(Value::array) != Some(keys))
    {
        return Err(format!("{name} has target-dependent members"));
    }
    let mut rows = Vec::new();
    for key in keys {
        let Some(Value::Number(raw)) = key.get("attributes") else {
            return Err("missing layout attributes".into());
        };
        let attrs: u8 = raw.parse::<u8>().map_err(|e| e.to_string())?;
        if attrs & perry_abi::LAYOUT_KEY_PRIVATE != 0 {
            continue;
        }
        let atom = key.get("atom").ok_or("missing layout atom")?;
        let label = Value::String(crate::realm_layouts::key_text(atom)?).encode();
        let symbol =
            atom.get("kind") != Some(&Value::Number(perry_abi::ATOM_KIND_STRING.to_string()));
        let label = if symbol { format!("[{label}]") } else { label };
        let Some(Value::Object(halves)) = key.get("accessor") else {
            return Err(format!("{name}.{label}: expected an accessor member"));
        };
        let halves = halves
            .iter()
            .map(|(side, value)| format!("{side}={}", value.encode()))
            .collect::<Vec<_>>()
            .join(",");
        let flags = match (
            attrs & perry_abi::LAYOUT_KEY_NON_ENUMERABLE == 0,
            attrs & perry_abi::LAYOUT_KEY_NON_CONFIGURABLE == 0,
        ) {
            (false, true) => "",
            (true, true) => ",attrs=enumerable|configurable",
            (true, false) => ",attrs=enumerable",
            (false, false) => ",attrs=none",
        };
        rows.push(format!("{label}=accessor({halves}){flags}"));
    }
    Ok(rows.join(";"))
}

pub(super) fn prototype(expression: &str, entry: &[Token<'_>]) -> Result<Value, String> {
    let args = expression
        .strip_prefix("crate::object::layout_desc::alloc_layout_prototype(")
        .and_then(|s| s.strip_suffix(')'))
        .ok_or("invalid layout prototype allocator")?;
    let ts = tokens(args)?;
    let args = info::split(&ts, ",");
    if args.len() != 2 {
        return Err("prototype allocator requires layout and room".into());
    }
    let layout = info::text(args[0]);
    let name = layout
        .strip_prefix("crate::object::runtime_layouts::")
        .and_then(|s| s.strip_suffix("::desc()"))
        .ok_or("prototype birth requires its existing layout expression")?;
    let fields = descriptor(
        include_str!("../../perry-runtime/src/object/runtime_layouts/builtin_prototypes.rs"),
        name,
    )
    .or_else(|_| {
        descriptor(
            include_str!("../../perry-runtime/src/object/runtime_layouts/family_prototypes.rs"),
            name,
        )
    })
    .or_else(|_| {
        descriptor(
            include_str!("../../perry-runtime/src/object/runtime_layouts/node_prototypes.rs"),
            name,
        )
    })
    .or_else(|_| {
        descriptor(
            include_str!("../../perry-runtime/src/object/runtime_layouts/stream_prototypes.rs"),
            name,
        )
    })
    .or_else(|_| {
        descriptor(
            include_str!(
                "../../perry-runtime/src/object/runtime_layouts/typed_array_prototypes.rs"
            ),
            name,
        )
    })?;
    // A seventh field names the realm cells that own the layout (`realm = [..]`).
    let owned = fields.len() == 7 && fields[6].starts_with("realm=");
    if !(fields.len() == 6 || owned) || fields[1].clone().strip_prefix("kind=").is_none() {
        return Err("prototype layout must declare its kind".into());
    }
    let null = fields[4] == "crate::object::layout_desc::LAYOUT_PROTO_NULL";
    let ordinary = fields[4] == "crate::object::layout_desc::LAYOUT_PROTO_OBJECT";
    if !null && !ordinary {
        return Err("unsupported layout prototype inheritance".into());
    }
    let mut d = birth::birth(
        &tokens(if null {
            "js_object_alloc_null_proto(0,0)"
        } else {
            "js_object_alloc(0,0)"
        })?,
        entry,
    )?;
    let kind = fields[1].clone();
    // The layout prototype allocator owns the layout and marks the prototype
    // at birth.
    super::derive::restate(&mut d, |birth| {
        birth.prototype_mark = PrototypeMark::AtBirth;
        birth.layout = match kind.as_str() {
            "kind=LAYOUT_KIND_UNMARKED" => ObjectLayout::Unmarked,
            "kind=LAYOUT_KIND_CALLABLE" => ObjectLayout::Callable,
            _ => ObjectLayout::PlainOrdinary,
        };
    })?;
    let Value::Object(map) = &mut d else {
        unreachable!()
    };
    if kind == "kind=LAYOUT_KIND_CALLABLE" {
        if let Some(bits) = map["properties"]
            .array()
            .unwrap()
            .iter()
            .find(|p| p.get("key").and_then(Value::string) == Some("length"))
            .and_then(|p| p.get("value"))
            .and_then(|v| v.get("value"))
            .and_then(Value::string)
        {
            let bits = u64::from_str_radix(bits, 16).map_err(|e| e.to_string())?;
            map.insert(
                "length".into(),
                Value::Number(f64::from_bits(bits).to_string()),
            );
        }
    }
    Ok(d)
}
/// An ordinary object born on a declared static layout
/// (`perry_alloc_layout(runtime_layouts::X::desc())`): the layout's kind
/// decides its classification; it is not marked as a prototype at birth.
pub(super) fn ordinary(expression: &str, entry: &[Token<'_>]) -> Result<Value, String> {
    let name = expression
        .strip_prefix(
            "crate::object::layout_desc::perry_alloc_layout(crate::object::runtime_layouts::",
        )
        .and_then(|s| s.strip_suffix("::desc())"))
        .ok_or("invalid layout birth")?;
    // `runtime_layout!(NAME, [kind = K,] family, variant, proto, [keys])`;
    // an omitted kind is the plain ordinary kind 0.
    let fields = descriptor(
        include_str!("../../perry-runtime/src/object/runtime_layouts/stream_prototypes.rs"),
        name,
    )
    .or_else(|_| {
        descriptor(
            include_str!("../../perry-runtime/src/object/runtime_layouts/global_atoms.rs"),
            name,
        )
    })?;
    let (kind, rest) = match fields.get(1).and_then(|f| f.strip_prefix("kind=")) {
        Some(kind) => (kind.to_owned(), &fields[2..]),
        None => ("0".to_owned(), &fields[1..]),
    };
    let layout = match kind.as_str() {
        "0" => ObjectLayout::PlainOrdinary,
        "LAYOUT_KIND_UNMARKED" => ObjectLayout::Unmarked,
        _ => return Err(format!("{name}: unsupported static layout kind")),
    };
    if rest.get(2).map(String::as_str) != Some("crate::object::layout_desc::LAYOUT_PROTO_OBJECT") {
        return Err(format!("{name}: unsupported static layout inheritance"));
    }
    let mut d = birth::birth(&tokens("js_object_alloc(0,0)")?, entry)?;
    super::derive::restate(&mut d, |birth| birth.layout = layout)?;
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prototype_layout_is_required_and_controls_null_and_callable_flags() {
        // The layout decides both facts. Callable is a header bit; a null
        // [[Prototype]] is the layout's shape identity (#13666), recorded as
        // the birth fact and the absent prototype, never as a header bit.
        // Both holders are prototype-marked and carry a non-enumerable
        // constructor, hence NEVER_MOVE and HAS_DESCRIPTORS.
        let common = perry_abi::OBJ_FLAG_HAS_DESCRIPTORS | perry_abi::OBJ_FLAG_NEVER_MOVE;
        for (layout, entry, null, callable) in [
            (
                "OBJECT_PROTOTYPE",
                "Object.prototype, members = { constructor; }",
                true,
                false,
            ),
            (
                "FUNCTION_PROTOTYPE",
                "Function.prototype, members = { constructor; }",
                false,
                true,
            ),
        ] {
            let d = prototype(&format!("crate::object::layout_desc::alloc_layout_prototype(crate::object::runtime_layouts::{layout}::desc(),0)"), &tokens(entry).unwrap()).unwrap();
            let header = d.get("header").unwrap();
            let reserved = if callable {
                common | perry_abi::GC_OBJECT_CALLABLE
            } else {
                common
            };
            assert_eq!(
                header.get("reserved").unwrap().encode(),
                reserved.to_string(),
                "{layout}"
            );
            let facts = header.get("@birth").unwrap();
            assert_eq!(
                facts.get("null_prototype"),
                Some(&Value::Bool(null)),
                "{layout}"
            );
            assert_eq!(
                facts.get("layout").and_then(Value::string) == Some("callable"),
                callable,
                "{layout}"
            );
            assert_eq!(d.get("prototype").is_none(), null, "{layout}");
        }
        assert!(descriptor("", "MISSING").is_err());
    }
}
