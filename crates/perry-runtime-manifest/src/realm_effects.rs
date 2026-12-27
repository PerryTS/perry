//! The `effects = { ... }` clause of a realm attribute: what a built-in does
//! to its inputs, in a few verbs. Parsed here into the manifest's JSON; the
//! typed schema is `realm_effect.rs` (serde, read by the compiler builds).
//!
//! ```text
//! effects  := "{" effect (";" effect)* ";"? "}"
//! effect   := reads(slot, ...) | coerce(slot, Protocol) | stores(operand -> slot) | stores(fresh)
//!           | sets_proto(slot, slot)
//!           | get_once(field(slot, key)) | push(local(N), operand) | unshift(local(N), operand)
//!           | calls(slot, this = operand, args = [operand, ...][, if_callable = N][, throws = host])
//!           | constructs(slot, args = [operand, ...][, throws = host])
//!           | returns(operand) | throws(operand) | identity(slot) | open | path(slot)
//! slot     := this | result | arg(N) | last_arg | rest(N) | returned(N) | thrown(N) | pool("node:m:what")
//!           | local(N) | elems(slot) | field(slot, key)
//! operand  := value ("|" value)*
//! value    := slot | array(operand, ...) | prim(kind | kind ...) | str("literal") | native(Realm.path)
//!           | fresh(Realm.path, elems = [operand, ...], fields = {key: operand, ...})
//! fresh fields may also hold accessor(get = Path, set = Path) with enumerable, non-configurable attributes.
//!           | species(slot, [indices,] args = [operand, ...], elems = [slot, ...])
//!           | interned("family", prefix = "..", suffix = "..", fields = {key: operand, ...})
//!           | runtime_error   (the runtime-made Error of a failed operation: own errno, code, syscall, path, dest primitives)
//!
//! `returned(N)`: the value the N-th `calls` of this declaration (0-based)
//! returned; a value only: an operand, a store source or a coerced slot
//! (`sort` runs ToNumber on its comparator's result).
//! `fresh(..)`: an object the call makes: elements and own data fields
//! holding the operands. `native(path)`: the host function value the
//! realm declares at `path` (its body declares its own effects).
//! `species(..)`: ArraySpeciesCreate on the slot (see
//! `RealmOperand::Species`); `indices`: the result keeps the slot's
//! length and holes (`map`).
//! `path(slot)`: what node does to a PathLike argument (getValidatedPath:
//! `toPathIfFileURL`, then the type check), as the reads and coercions it
//! stands for (`path_effects`).
//! Protocol := ToPrimitive | Iterate | IterNext | IterResult | AsyncIterate | Json | HasInstance | OwnKeys | ShallowInspect
//! kind     := undefined | null | bool | num | str | bigint | symbol
//! ```
use super::Token;
use super::info;
use crate::realm_json::Value;

fn object(entries: Vec<(&str, Value)>) -> Value {
    Value::Object(entries.into_iter().map(|(k, v)| (k.into(), v)).collect())
}

fn tagged(tag: &str, value: Value) -> Value {
    object(vec![(tag, value)])
}

/// `name ( inner )` -> (name, inner); a bare word -> (name, None).
fn call<'a, 's>(ts: &'a [Token<'s>]) -> Result<(&'s str, Option<&'a [Token<'s>]>), String> {
    let text = info::text(ts);
    match ts {
        [] => Err("empty effect term".into()),
        [word] => Ok((word.text, None)),
        [word, open, inner @ .., close] if open.text == "(" && close.text == ")" => {
            Ok((word.text, Some(inner)))
        }
        _ => Err(format!("malformed effect term `{text}`")),
    }
}

fn index(name: &str, inner: Option<&[Token<'_>]>) -> Result<Value, String> {
    let text = inner.map(info::text).unwrap_or_default();
    let n: u8 = text
        .parse()
        .map_err(|_| format!("{name}(N) needs an argument index, got `{name}({text})`"))?;
    Ok(Value::Number(n.to_string()))
}

/// Builds the slot outermost-first, so steps come out innermost-first.
fn slot(ts: &[Token<'_>]) -> Result<Value, String> {
    let (name, inner) = call(ts)?;
    let (root, steps) = match (name, inner) {
        ("last_arg", None) => (Value::String("last_arg".into()), Vec::new()),
        ("this", None) => (Value::String("this".into()), Vec::new()),
        ("result", None) => (Value::String("result".into()), Vec::new()),
        ("callee", None) => (Value::String("callee".into()), Vec::new()),
        ("arg" | "rest" | "returned" | "thrown" | "local", Some(_)) => {
            (tagged(name, index(name, inner)?), Vec::new())
        }
        ("native", Some(inner)) => (
            tagged("native", Value::String(super::facts::path(inner)?)),
            Vec::new(),
        ),
        ("pool", Some(inner)) => {
            let name = string(inner).ok_or("pool(\"node:<module>:<what>\") takes one string")?;
            (tagged("pool", Value::String(name)), Vec::new())
        }
        (step @ ("elems" | "got" | "iterated" | "values" | "proto"), Some(inner)) => {
            let Value::Object(mut base) = slot(inner)? else {
                unreachable!()
            };
            let Some(Value::Array(mut steps)) = base.remove("steps") else {
                unreachable!()
            };
            let tag = if step == "values" { "own_values" } else { step };
            steps.push(Value::String(tag.into()));
            (base.remove("root").unwrap(), steps)
        }
        ("strkey", Some(inner)) => {
            let Value::Object(mut base) = slot(inner)? else {
                unreachable!()
            };
            let Some(Value::Array(mut steps)) = base.remove("steps") else {
                unreachable!()
            };
            steps.push(Value::String("str_key".into()));
            (base.remove("root").unwrap(), steps)
        }
        (step @ ("field" | "islot"), Some(inner)) => {
            let parts = info::split(inner, ",");
            let [of, key] = parts.as_slice() else {
                return Err(format!("{step}(slot, key) takes a slot and a key"));
            };
            let field = match key {
                [t] => {
                    let key = t.string.clone().unwrap_or_else(|| t.text.to_owned());
                    if key.is_empty() {
                        return Err("field key is empty".into());
                    }
                    tagged(
                        if step == "field" { "field" } else { "internal" },
                        Value::String(key),
                    )
                }
                _ if step == "field" => match call(key)? {
                    ("arg", Some(inner)) => tagged("field_arg", index("arg", Some(inner))?),
                    ("symbol", Some([atom])) => {
                        tagged("field_symbol_atom", Value::String(atom.text.to_owned()))
                    }
                    _ => {
                        return Err(
                            "computed field key must be arg(N) or a declared symbol atom".into(),
                        );
                    }
                },
                _ => {
                    return Err(format!(
                        "internal slot name must be literal, got `{}`",
                        info::text(key)
                    ));
                }
            };
            let Value::Object(mut base) = slot(of)? else {
                unreachable!()
            };
            let Some(Value::Array(mut steps)) = base.remove("steps") else {
                unreachable!()
            };
            steps.push(field);
            (base.remove("root").unwrap(), steps)
        }
        _ => {
            return Err(format!(
                "unknown effect slot `{}` (this, result, callee, arg(N), rest(N), returned(N), thrown(N), pool(\"name\"), elems(slot), got(slot), iterated(slot), values(slot), proto(slot), strkey(slot), field(slot, key), islot(slot, name))",
                info::text(ts)
            ));
        }
    };
    Ok(object(vec![("root", root), ("steps", Value::Array(steps))]))
}

/// One string token's text (`"node:diagnostics_channel:subscribers"`).
fn string(ts: &[Token<'_>]) -> Option<String> {
    match ts {
        [t] => t.string.clone().filter(|s| !s.is_empty()),
        _ => None,
    }
}

fn slots(ts: &[Token<'_>]) -> Result<Vec<Value>, String> {
    if ts.is_empty() {
        return Ok(Vec::new());
    }
    info::split(ts, ",").into_iter().map(slot).collect()
}

fn bracketed<'a, 's>(what: &str, ts: &'a [Token<'s>]) -> Result<&'a [Token<'s>], String> {
    match ts {
        [open, inner @ .., close] if open.text == "[" && close.text == "]" => Ok(inner),
        _ => Err(format!("{what} must be a [list]")),
    }
}

fn keyword<'a, 's>(key: &str, ts: &'a [Token<'s>]) -> Result<&'a [Token<'s>], String> {
    match ts {
        [k, eq, rest @ ..] if k.text == key && eq.text == "=" && !rest.is_empty() => Ok(rest),
        _ => Err(format!("expected `{key} = ...`, got `{}`", info::text(ts))),
    }
}

fn operand(ts: &[Token<'_>]) -> Result<Value, String> {
    let members = info::split(ts, "|");
    if members.len() > 1 {
        let members = members
            .into_iter()
            .map(value)
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(tagged("union", Value::Array(members)));
    }
    value(ts)
}

fn value(ts: &[Token<'_>]) -> Result<Value, String> {
    let (name, inner) = call(ts)?;
    match (name, inner) {
        ("str", Some([literal])) if literal.string.is_some() => Ok(tagged(
            "str",
            Value::String(literal.string.clone().unwrap()),
        )),
        ("str", _) => Err("str needs one string literal".into()),
        ("integer", Some(inner)) => {
            let value: i32 = info::text(inner)
                .parse()
                .map_err(|_| "integer requires an i32 literal")?;
            Ok(tagged("integer", Value::Number(value.to_string())))
        }
        ("prim", Some(inner)) => {
            let kinds = info::split(inner, "|")
                .into_iter()
                .map(|kind| match info::text(kind).as_str() {
                    k @ ("undefined" | "null" | "bool" | "true" | "false" | "num" | "str" | "bigint" | "symbol") => {
                        Ok(Value::String(k.into()))
                    }
                    k => Err(format!(
                        "unknown primitive kind `{k}` (undefined, null, bool, num, str, bigint, symbol)"
                    )),
                })
                .collect::<Result<Vec<_>, _>>()?;
            if kinds.is_empty() {
                return Err("prim() names no primitive kind".into());
            }
            Ok(tagged("prim", Value::Array(kinds)))
        }
        ("array", Some(inner)) => {
            let items = info::split(inner, ",")
                .into_iter()
                .map(operand)
                .collect::<Result<Vec<_>, _>>()?;
            Ok(tagged(
                "array",
                object(vec![
                    ("site", Value::Number(ts[0].start.to_string())),
                    ("items", Value::Array(items)),
                ]),
            ))
        }
        ("fresh", Some(inner)) => {
            let usage = "fresh(Proto, elems = [operand, ...], fields = {key: operand, ...}, slots = {name: operand, ...})";
            let parts = info::split(inner, ",");
            let [proto, rest @ ..] = parts.as_slice() else {
                return Err(format!("{usage} takes a prototype"));
            };
            let mut elems: Option<Vec<Value>> = None;
            let mut fields: Option<Vec<Value>> = None;
            let mut slots: Option<Vec<Value>> = None;
            for part in rest {
                match part.first().map(|t| t.text) {
                    Some("elems") if elems.is_none() => {
                        let list = bracketed("fresh elems", keyword("elems", part)?)?;
                        elems = Some(if list.is_empty() {
                            Vec::new()
                        } else {
                            info::split(list, ",")
                                .into_iter()
                                .map(operand)
                                .collect::<Result<Vec<_>, _>>()?
                        });
                    }
                    Some(which @ ("fields" | "slots"))
                        if (which == "fields" && fields.is_none())
                            || (which == "slots" && slots.is_none()) =>
                    {
                        let block = match keyword(which, part)? {
                            [open, inner @ .., close] if open.text == "{" && close.text == "}" => {
                                inner
                            }
                            _ => {
                                return Err(format!(
                                    "fresh {which} must be a {{key: operand, ...}} block"
                                ));
                            }
                        };
                        let mut keys: Vec<String> = Vec::new();
                        let mut list = Vec::new();
                        for field in info::split(block, ",") {
                            let malformed =
                                || format!("malformed fresh field `{}`", info::text(field));
                            let [key, colon, value @ ..] = field else {
                                return Err(malformed());
                            };
                            if colon.text != ":" || value.is_empty() {
                                return Err(malformed());
                            }
                            let key = key.text.trim_matches('"').to_string();
                            if keys.contains(&key) {
                                return Err(format!("fresh {which} `{key}` declared twice"));
                            }
                            if which == "fields"
                                && let [tag, open, inner @ .., close] = value
                                && tag.text == "accessor"
                                && open.text == "("
                                && close.text == ")"
                            {
                                let halves = super::birth::accessor_halves(inner)?;
                                list.push(object(vec![
                                    ("key", Value::String(key.clone())),
                                    (
                                        "accessor",
                                        Value::Object(
                                            halves
                                                .into_iter()
                                                .map(|(side, name)| (side, Value::String(name)))
                                                .collect(),
                                        ),
                                    ),
                                    ("enumerable", Value::Bool(true)),
                                    ("configurable", Value::Bool(false)),
                                ]));
                                keys.push(key);
                                continue;
                            }
                            list.push(object(vec![
                                ("key", Value::String(key.clone())),
                                ("value", operand(value)?),
                            ]));
                            keys.push(key);
                        }
                        if which == "fields" {
                            fields = Some(list);
                        } else {
                            slots = Some(list);
                        }
                    }
                    _ => return Err(format!("{usage}: unexpected `{}`", info::text(part))),
                }
            }
            // No internal slots: the form a declaration without them always had.
            let mut parts = vec![
                ("proto", Value::String(super::facts::path(proto)?)),
                ("elems", Value::Array(elems.unwrap_or_default())),
                ("fields", Value::Array(fields.unwrap_or_default())),
            ];
            if let Some(slots) = slots.filter(|s| !s.is_empty()) {
                parts.push(("slots", Value::Array(slots)));
            }
            Ok(tagged("fresh", object(parts)))
        }
        ("promise", Some(inner)) => {
            let usage = "promise(operand | .., reject = operand | ..)";
            let members = |v: Value| match v {
                Value::Object(mut o) if o.contains_key("union") => match o.remove("union") {
                    Some(Value::Array(us)) => us,
                    _ => unreachable!(),
                },
                v => vec![v],
            };
            let parts = info::split(inner, ",");
            let (value, reject) = match parts.as_slice() {
                [v] => (operand(v)?, None),
                [v, r] if r.first().map(|t| t.text) == Some("reject") => {
                    (operand(v)?, Some(operand(keyword("reject", r)?)?))
                }
                _ => return Err(format!("{usage}: malformed `{}`", info::text(inner))),
            };
            Ok(tagged(
                "promise",
                object(vec![
                    ("value", Value::Array(members(value))),
                    (
                        "reject",
                        Value::Array(reject.map(members).unwrap_or_default()),
                    ),
                ]),
            ))
        }
        ("interned", Some(inner)) => {
            let usage = "interned(\"family\", prefix = \"..\", suffix = \"..\", fields = {key: operand, ...})";
            let parts = info::split(inner, ",");
            let [family, rest @ ..] = parts.as_slice() else {
                return Err(format!("{usage} takes a family"));
            };
            let family =
                string(family).ok_or_else(|| format!("{usage}: the family is a string"))?;
            let mut out = vec![("family", Value::String(family))];
            for part in rest {
                match part.first().map(|t| t.text) {
                    Some(k @ ("prefix" | "suffix")) if !out.iter().any(|(o, _)| *o == k) => {
                        let v = string(keyword(k, part)?)
                            .ok_or_else(|| format!("{usage}: {k} is a string"))?;
                        out.push((
                            if k == "prefix" { "prefix" } else { "suffix" },
                            Value::String(v),
                        ));
                    }
                    Some("fields") if !out.iter().any(|(o, _)| *o == "fields") => {
                        let block = match keyword("fields", part)? {
                            [open, inner @ .., close] if open.text == "{" && close.text == "}" => {
                                inner
                            }
                            _ => {
                                return Err(format!(
                                    "{usage}: fields must be a {{key: operand, ...}} block"
                                ));
                            }
                        };
                        let mut keys: Vec<String> = Vec::new();
                        let mut list = Vec::new();
                        for field in info::split(block, ",") {
                            let [key, colon, value @ ..] = field else {
                                return Err(format!(
                                    "malformed interned field `{}`",
                                    info::text(field)
                                ));
                            };
                            if colon.text != ":" || value.is_empty() {
                                return Err(format!(
                                    "malformed interned field `{}`",
                                    info::text(field)
                                ));
                            }
                            let key = key.text.trim_matches('"').to_string();
                            if keys.contains(&key) {
                                return Err(format!("interned field `{key}` declared twice"));
                            }
                            list.push(object(vec![
                                ("key", Value::String(key.clone())),
                                ("value", operand(value)?),
                            ]));
                            keys.push(key);
                        }
                        out.push(("fields", Value::Array(list)));
                    }
                    _ => return Err(format!("{usage}: unexpected `{}`", info::text(part))),
                }
            }
            Ok(tagged("interned", object(out)))
        }
        ("native", Some(inner)) => Ok(tagged("native", Value::String(super::facts::path(inner)?))),
        ("namespace", Some(inner)) => Ok(tagged(
            "namespace",
            Value::String(super::facts::path(inner)?),
        )),
        ("bound", None) => Ok(Value::String("bound".into())),
        ("json", None) => Ok(Value::String("json".into())),
        // The runtime-made Error of a failed operation (`RealmOperand::RuntimeError`).
        ("runtime_error", None) => Ok(Value::String("runtime_error".into())),
        // `clone(any)`: what a sender outside the program posted.
        ("clone", Some(inner)) if info::text(inner) == "any" => {
            Ok(tagged("clone", Value::String("any".into())))
        }
        ("clone", Some(inner)) => Ok(tagged("clone", slot(inner)?)),
        ("unknown", None) => Ok(Value::String("unknown".into())),
        ("never", None) => Ok(Value::String("never".into())),
        // `or(a, b)`: ECMAScript `a || b` (`RealmOperand::Or`).
        ("or", Some(inner)) => match info::split(inner, ",").as_slice() {
            [a, b] => Ok(tagged("or", Value::Array(vec![operand(a)?, operand(b)?]))),
            _ => Err(format!(
                "or(a, b) takes two operands: `{}`",
                info::text(inner)
            )),
        },
        // The object the runtime builds on runtime layout `L`
        // (`runtime_layout!`): its keys and their declared value types
        // (`realm_layouts::resolve_born` makes it a `fresh`).
        ("born", Some(inner)) => {
            let usage = "born(LAYOUT, proto = Prototype)";
            match info::split(inner, ",").as_slice() {
                [[layout], proto] if layout.string.is_none() => Ok(tagged(
                    "born",
                    object(vec![
                        ("layout", Value::String(layout.text.to_string())),
                        (
                            "proto",
                            Value::String(super::facts::path(keyword("proto", proto)?)?),
                        ),
                    ]),
                )),
                _ => Err(format!("{usage}: malformed `{}`", info::text(inner))),
            }
        }
        ("species", Some(inner)) => {
            let mut parts = info::split(inner, ",");
            let usage = "species(slot, [indices,] args = [operand, ...], elems = [slot, ...])";
            let indices = matches!(parts.get(1), Some([t]) if t.text == "indices");
            if indices {
                parts.remove(1);
            }
            let [of, args, rest @ ..] = parts.as_slice() else {
                return Err(format!("{usage} takes a slot, args and elems"));
            };
            let args = info::split(bracketed("species args", keyword("args", args)?)?, ",")
                .into_iter()
                .map(operand)
                .collect::<Result<Vec<_>, _>>()?;
            let elems = match rest {
                [] => Vec::new(),
                [elems] => slots(bracketed("species elems", keyword("elems", elems)?)?)?,
                _ => return Err(format!("{usage} takes a slot, args and elems")),
            };
            let mut entries = vec![
                ("of", slot(of)?),
                ("args", Value::Array(args)),
                ("elems", Value::Array(elems)),
            ];
            if indices {
                entries.push(("indices", Value::Bool(true)));
            }
            Ok(tagged("species", object(entries)))
        }
        _ => Ok(tagged("slot", slot(ts)?)),
    }
}

fn effect(ts: &[Token<'_>]) -> Result<Value, String> {
    let (verb, inner) = call(ts)?;
    let inner = || inner.ok_or_else(|| format!("effect `{verb}` needs (arguments)"));
    Ok(match verb {
        "open" if ts.len() == 1 => Value::String("open".into()),
        "reads" => {
            let read = slots(inner()?)?;
            if read.is_empty() {
                return Err("reads() names no slot".into());
            }
            tagged("reads", Value::Array(read))
        }
        "same_object" | "strict_equal" | "greater_than" | "is_integer" => {
            let parts = info::split(inner()?, ",");
            let [left, right] = parts.as_slice() else {
                return Err(format!("{verb} takes two operands"));
            };
            if verb != "is_integer" {
                tagged(
                    verb,
                    object(vec![("left", slot(left)?), ("right", slot(right)?)]),
                )
            } else {
                let value: i32 = info::text(right)
                    .parse()
                    .map_err(|_| "is_integer requires an integer literal")?;
                tagged(
                    verb,
                    object(vec![
                        ("slot", slot(left)?),
                        ("value", Value::Number(value.to_string())),
                    ]),
                )
            }
        }
        "choose" => tagged("choose", parse(inner()?)?),
        "yield" => tagged("yield", operand(inner()?)?),
        "bind" => tagged("bind", operand(inner()?)?),
        op @ ("increment" | "decrement") => tagged(
            "numeric_step",
            object(vec![
                ("slot", slot(inner()?)?),
                ("increment", Value::Bool(op == "increment")),
            ]),
        ),
        "when" => {
            let parts = info::split(inner()?, ",");
            let [bound, kind, body] = parts.as_slice() else {
                return Err("when(local(N), kind, { effects }) takes three parts".into());
            };
            let ("local", n) = call(bound)? else {
                return Err("when needs a bound local".into());
            };
            let kind = info::text(kind);
            if !matches!(
                kind.as_str(),
                "undefined"
                    | "defined"
                    | "nullish"
                    | "non_nullish"
                    | "truthy"
                    | "falsy"
                    | "true"
                    | "false"
                    | "callable"
                    | "array"
                    | "other"
                    | "other_defined"
            ) {
                return Err(format!("unknown when kind {kind}"));
            }
            tagged(
                "when",
                object(vec![
                    ("local", index("local", n)?),
                    ("kind", Value::String(kind)),
                    ("effects", parse(body)?),
                ]),
            )
        }
        "get_once" => tagged("get_once", slot(inner()?)?),
        "escapes" => tagged("escapes", slot(inner()?)?),
        "identity" => tagged("identity", slot(inner()?)?),
        "async_resource" => tagged("async_resource", slot(inner()?)?),
        "stores_bytes" => tagged("stores_bytes", slot(inner()?)?),
        "detaches" => tagged("detaches", slot(inner()?)?),
        "transfer_list" => tagged("transfer_list", slot(inner()?)?),
        "coerce" => {
            let parts = info::split(inner()?, ",");

            let [of, protocol] = parts.as_slice() else {
                return Err("coerce(slot, Protocol) takes a slot and a protocol".into());
            };
            let protocol = match info::text(protocol).as_str() {
                "ToPrimitive" => "to_primitive",
                "Iterate" => "iterate",
                "IterNext" => "iter_next",
                "IterResult" => "iter_result",
                "AsyncIterate" => "async_iterate",
                "Json" => "json",
                "HasInstance" => "has_instance",
                "OwnKeys" => "own_keys",
                "ShallowInspect" => "shallow_inspect",
                "Inspect" => "inspect",
                "Clone" => "clone",
                "Any" => return Err("coerce(.., Any) is not declarable: name the protocol".into()),
                p => {
                    return Err(format!(
                        "unknown protocol `{p}` (ToPrimitive, Iterate, IterNext, IterResult, AsyncIterate, Json, HasInstance, OwnKeys, ShallowInspect, Inspect, Clone)"
                    ));
                }
            };
            tagged(
                "coerce",
                object(vec![
                    ("slot", slot(of)?),
                    ("protocol", Value::String(protocol.into())),
                ]),
            )
        }
        "calls" => {
            let parts = info::split(inner()?, ",");
            let [callee, this, args, options @ ..] = parts.as_slice() else {
                return Err("calls requires a callee, receiver and arguments".into());
            };
            let mut fields = Vec::new();
            let mut host = false;
            for option in options {
                if let Ok(value) = keyword("if_callable", option) {
                    if fields.iter().any(|(name, _)| *name == "if_callable") {
                        return Err("duplicate if_callable".into());
                    }
                    fields.push(("if_callable", index("if_callable", Some(value))?));
                } else if !host && info::text(keyword("throws", option)?) == "host" {
                    host = true;
                } else {
                    return Err("invalid calls option".into());
                }
            }
            let args = info::split(bracketed("calls args", keyword("args", args)?)?, ",")
                .into_iter()
                .map(operand)
                .collect::<Result<Vec<_>, _>>()?;
            fields.extend([
                ("callee", slot(callee)?),
                ("this", operand(keyword("this", this)?)?),
                ("args", Value::Array(args)),
                ("host", Value::Bool(host)),
            ]);
            tagged("calls", object(fields))
        }
        // [[Construct]] of the slot's values with these arguments; its
        // object is `returned(N)` (`RealmEffect::Calls::construct`).
        "constructs" => {
            let parts = info::split(inner()?, ",");
            let (callee, args, host) = match parts.as_slice() {
                [callee, args] => (callee, args, false),
                [callee, args, option] if info::text(keyword("throws", option)?) == "host" => (callee, args, true),
                _ => return Err("constructs(slot, args = [operand, ...][, throws = host]) takes a constructor slot and arguments".into()),
            };
            let args = info::split(bracketed("constructs args", keyword("args", args)?)?, ",")
                .into_iter()
                .map(operand)
                .collect::<Result<Vec<_>, _>>()?;
            tagged(
                "calls",
                object(vec![
                    ("callee", slot(callee)?),
                    (
                        "this",
                        tagged(
                            "prim",
                            Value::Array(vec![Value::String("undefined".into())]),
                        ),
                    ),
                    ("args", Value::Array(args)),
                    ("host", Value::Bool(host)),
                    ("construct", Value::Bool(true)),
                ]),
            )
        }
        method @ ("push" | "unshift") => {
            let parts = info::split(inner()?, ",");
            let [receiver, item] = parts.as_slice() else {
                return Err(format!("{method}(local(N), operand) takes two operands"));
            };
            if !matches!(call(receiver)?, ("local", Some(_))) {
                return Err(format!("{method} requires a bound receiver"));
            }
            let recv = slot(receiver)?;
            let Value::Object(mut callee) = recv.clone() else {
                unreachable!()
            };
            callee.insert(
                "steps".into(),
                Value::Array(vec![tagged("field", Value::String(method.into()))]),
            );
            tagged(
                "calls",
                object(vec![
                    ("callee", Value::Object(callee)),
                    ("this", tagged("slot", recv)),
                    ("args", Value::Array(vec![operand(item)?])),
                    ("host", Value::Bool(false)),
                ]),
            )
        }
        "stores" => {
            let inner = inner()?;
            if let [word] = inner {
                if word.text == "fresh" {
                    // The body stores only into objects it creates itself.
                    return Ok(Value::String("stores_fresh".into()));
                }
            }
            let arrow = inner
                .windows(2)
                .position(|w| w[0].text == "-" && w[1].text == ">")
                .ok_or("stores(src -> dst) needs `->`")?;
            let src = match operand(&inner[..arrow])? {
                Value::Object(mut obj) if obj.contains_key("slot") => obj.remove("slot").unwrap(),
                other => other,
            };
            tagged(
                "stores",
                object(vec![("src", src), ("dst", slot(&inner[arrow + 2..])?)]),
            )
        }
        // `sets_proto(obj, proto)`: Object.setPrototypeOf(obj, proto).
        "sets_proto" => {
            let parts = info::split(inner()?, ",");
            let [obj, proto] = parts.as_slice() else {
                return Err("sets_proto(slot, slot) takes the object and its new prototype".into());
            };
            tagged(
                "sets_proto",
                object(vec![("obj", slot(obj)?), ("proto", slot(proto)?)]),
            )
        }
        "returns" | "throws" => tagged(verb, operand(inner()?)?),
        // `util_format(rest(N))`: the body formats its arguments from N with
        // `js_util_format` (console.log).
        "util_format" => match call(inner()?)? {
            ("rest", Some(i)) => tagged("util_format", tagged("rest", index("rest", Some(i))?)),
            _ => return Err("util_format(rest(N)) names the first formatted argument".into()),
        },
        _ => {
            return Err(format!(
                "unknown effect `{}` (reads, coerce, calls, stores, sets_proto, returns, throws, identity, open, path)",
                info::text(ts)
            ));
        }
    })
}

/// `slot` one step further in: `field(slot, key)` or `elems(slot)`.
fn step(slot: &Value, step: Value) -> Value {
    let mut slot = slot.clone();
    if let Value::Object(map) = &mut slot {
        if let Some(Value::Array(steps)) = map.get_mut("steps") {
            steps.push(step);
        }
    }
    slot
}

fn field(slot: &Value, key: &str) -> Value {
    step(slot, tagged("field", Value::String(key.into())))
}

/// `path(slot)`: node's getValidatedPath on a PathLike argument (node 22..26,
/// lib/internal/url.js and lib/internal/errors.js; traced with a Proxy):
/// - `isURL`: `href`, `protocol`, `auth`, `path` ([[Get]], truthiness only);
/// - `fileURLToPath` of a URL-like value: `protocol`, `hostname`, `pathname`;
///   the pathname's `length` and elements, and ToString of it
///   (`decodeURIComponent`); on Windows ToString of `hostname`
///   (`domainToUnicode`);
/// - a value of another type throws ERR_INVALID_ARG_TYPE, whose message
///   (`determineSpecificType`) reads `name` of a function, `constructor`
///   and its `name` of an object (both ToString in a template), else runs
///   `util.inspect(v, { depth: -1 })` on it (`ShallowInspect`; before the
///   `[util.inspect.custom]` hook it reads the `prototype` of the
///   constructor).
/// A getter under any other key never runs.
/// The body keeps nothing and calls nothing else.
fn path_effects(s: &Value) -> Vec<Value> {
    let pathname = field(s, "pathname");
    let constructor = field(s, "constructor");
    let reads = [
        "href",
        "protocol",
        "auth",
        "path",
        "hostname",
        "pathname",
        "constructor",
        "name",
    ]
    .into_iter()
    .map(|k| field(s, k))
    .chain([
        field(&pathname, "length"),
        step(&pathname, Value::String("elems".into())),
        field(&constructor, "name"),
        field(&constructor, "prototype"),
    ])
    .collect();
    let coerce = |slot: Value, protocol: &str| {
        tagged(
            "coerce",
            object(vec![
                ("slot", slot),
                ("protocol", Value::String(protocol.into())),
            ]),
        )
    };
    vec![
        tagged("reads", Value::Array(reads)),
        coerce(pathname, "to_primitive"),
        coerce(field(s, "hostname"), "to_primitive"),
        coerce(field(&constructor, "name"), "to_primitive"),
        coerce(field(s, "name"), "to_primitive"),
        coerce(s.clone(), "shallow_inspect"),
    ]
}

/// The value of `effects = { ... }`: the list of effects, in source order.
pub(super) fn parse(ts: &[Token<'_>]) -> Result<Value, String> {
    let inner = match ts {
        [open, inner @ .., close] if open.text == "{" && close.text == "}" => inner,
        _ => return Err("effects must be a { verb(..); ... } block".into()),
    };
    let mut effects = Vec::new();
    for e in info::split(inner, ";")
        .into_iter()
        .filter(|e| !e.is_empty())
    {
        match call(e) {
            Ok(("path", Some(of))) => effects.extend(path_effects(
                &slot(of).map_err(|err| format!("effects: path: {err}"))?,
            )),
            _ => effects.push(effect(e).map_err(|err| format!("effects: {err}"))?),
        }
    }
    if effects.is_empty() {
        return Err(
            "effects: empty block (omit `effects` for unknown code, or write `open`)".into(),
        );
    }
    let open = effects
        .iter()
        .filter(|e| matches!(e, Value::String(s) if s == "open"))
        .count();
    if open != 0 && effects.len() > 1 {
        return Err("effects: `open` cannot be combined with other effects".into());
    }
    Ok(Value::Array(effects))
}

/// A runtime layout key's value type (`ATOM: (operand) @ slot`): an operand
/// of this grammar, read by `realm_layouts`.
pub(crate) fn layout_key_type(ts: &[Token<'_>]) -> Result<Value, String> {
    operand(ts)
}

/// Text form, for tests and tools: `{ reads(this); returns(prim(num)) }` -> JSON.
pub fn parse_text(text: &str) -> Result<String, String> {
    let ts = super::tokens(text)?;
    Ok(parse(&ts)?.encode())
}

#[cfg(test)]
mod tests {
    use super::parse_text;

    /// `proto(s)` is a value step; `never` a whole result.
    #[test]
    fn proto_step_and_never_result_parse() {
        assert_eq!(
            parse_text("{ returns(proto(this)) }").unwrap(),
            r#"[{"returns":{"slot":{"root":"this","steps":["proto"]}}}]"#
        );
        assert_eq!(
            parse_text("{ returns(never) }").unwrap(),
            r#"[{"returns":"never"}]"#
        );
    }

    #[test]
    fn computed_field_binds_the_key_to_the_writer_argument() {
        assert_eq!(
            parse_text("{ stores(elems(field(field(this, events), arg(0))) -> field(field(this, events), arg(1))) }").unwrap(),
            r#"[{"stores":{"dst":{"root":"this","steps":[{"field":"events"},{"field_arg":1}]},"src":{"root":"this","steps":[{"field":"events"},{"field_arg":0},"elems"]}}}]"#
        );
        assert!(parse_text("{ returns(islot(this, arg(0))) }").is_err());
    }

    #[test]
    fn fresh_array_can_be_stored_under_an_argument_key() {
        let json = parse_text(
            "{ stores(fresh(Array.prototype, elems = [arg(1), arg(2)]) -> field(arg(0), arg(3))) }",
        )
        .unwrap();
        assert_eq!(
            json,
            r#"[{"stores":{"dst":{"root":{"arg":0},"steps":[{"field_arg":3}]},"src":{"fresh":{"elems":[{"slot":{"root":{"arg":1},"steps":[]}},{"slot":{"root":{"arg":2},"steps":[]}}],"fields":[],"proto":"Array.prototype"}}}}]"#
        );
    }

    #[test]
    fn each_verb_parses_to_the_schema_form() {
        assert_eq!(
            parse_text(r#"{ returns(str("listening") | str("")) }"#).unwrap(),
            r#"[{"returns":{"union":[{"str":"listening"},{"str":""}]}}]"#
        );
        assert!(parse_text("{ returns(str(listening)) }").is_err());
        assert_eq!(
            parse_text("{ throws(fresh(TypeError.prototype) | fresh(RangeError.prototype)) }")
                .unwrap(),
            r#"[{"throws":{"union":[{"fresh":{"elems":[],"fields":[],"proto":"TypeError.prototype"}},{"fresh":{"elems":[],"fields":[],"proto":"RangeError.prototype"}}]}}]"#
        );
        assert_eq!(
            parse_text("{ reads(this, elems(arg(0))) }").unwrap(),
            r#"[{"reads":[{"root":"this","steps":[]},{"root":{"arg":0},"steps":["elems"]}]}]"#
        );
        assert_eq!(
            parse_text("{ coerce(elems(this), ToPrimitive) }").unwrap(),
            r#"[{"coerce":{"protocol":"to_primitive","slot":{"root":"this","steps":["elems"]}}}]"#
        );
        assert_eq!(
            parse_text("{ calls(arg(0), this = arg(1), args = [elems(this), prim(num), this]) }")
                .unwrap(),
            r#"[{"calls":{"args":[{"slot":{"root":"this","steps":["elems"]}},{"prim":["num"]},{"slot":{"root":"this","steps":[]}}],"callee":{"root":{"arg":0},"steps":[]},"host":false,"this":{"slot":{"root":{"arg":1},"steps":[]}}}}]"#
        );
        assert_eq!(
            parse_text(
                "{ calls(field(this, once), this = this, args = [last_arg], if_callable = 0) }"
            )
            .unwrap(),
            r#"[{"calls":{"args":[{"slot":{"root":"last_arg","steps":[]}}],"callee":{"root":"this","steps":[{"field":"once"}]},"host":false,"if_callable":0,"this":{"slot":{"root":"this","steps":[]}}}}]"#
        );
        assert_eq!(
            parse_text("{ stores(rest(0) -> elems(this)); }").unwrap(),
            r#"[{"stores":{"dst":{"root":"this","steps":["elems"]},"src":{"root":{"rest":0},"steps":[]}}}]"#
        );
        assert_eq!(
            parse_text("{ returns(prim(num | undefined)); returns(fresh(Array.prototype, elems = [elems(this)])); returns(field(this, \"k\")) }").unwrap(),
            r#"[{"returns":{"prim":["num","undefined"]}},{"returns":{"fresh":{"elems":[{"slot":{"root":"this","steps":["elems"]}}],"fields":[],"proto":"Array.prototype"}}},{"returns":{"slot":{"root":"this","steps":[{"field":"k"}]}}}]"#
        );
        assert_eq!(
            parse_text("{ calls(arg(0), this = arg(1), args = [got(this)]) }").unwrap(),
            r#"[{"calls":{"args":[{"slot":{"root":"this","steps":["got"]}}],"callee":{"root":{"arg":0},"steps":[]},"host":false,"this":{"slot":{"root":{"arg":1},"steps":[]}}}}]"#
        );
        assert_eq!(parse_text("{ open }").unwrap(), r#"["open"]"#);
        assert_eq!(
            parse_text("{ identity(arg(0)); identity(elems(this)) }").unwrap(),
            r#"[{"identity":{"root":{"arg":0},"steps":[]}},{"identity":{"root":"this","steps":["elems"]}}]"#
        );
        assert_eq!(
            parse_text("{ coerce(arg(0), ShallowInspect) }").unwrap(),
            r#"[{"coerce":{"protocol":"shallow_inspect","slot":{"root":{"arg":0},"steps":[]}}}]"#
        );
        // A slot more than one step deep.
        assert_eq!(
            parse_text("{ reads(field(field(arg(0), pathname), length)) }").unwrap(),
            r#"[{"reads":[{"root":{"arg":0},"steps":[{"field":"pathname"},{"field":"length"}]}]}]"#
        );
        assert_eq!(
            parse_text("{ reads(this); stores(fresh) }").unwrap(),
            r#"[{"reads":[{"root":"this","steps":[]}]},"stores_fresh"]"#
        );
        assert_eq!(
            parse_text("{ calls(arg(0), this = arg(1), args = [elems(this), prim(num) | elems(this)]); returns(fresh(Array.prototype, elems = [returned(0)])) }").unwrap(),
            r#"[{"calls":{"args":[{"slot":{"root":"this","steps":["elems"]}},{"union":[{"prim":["num"]},{"slot":{"root":"this","steps":["elems"]}}]}],"callee":{"root":{"arg":0},"steps":[]},"host":false,"this":{"slot":{"root":{"arg":1},"steps":[]}}}},{"returns":{"fresh":{"elems":[{"slot":{"root":{"returned":0},"steps":[]}}],"fields":[],"proto":"Array.prototype"}}}]"#
        );
        assert_eq!(
            parse_text("{ returns(species(this, args = [prim(num)], elems = [elems(this)])) }")
                .unwrap(),
            r#"[{"returns":{"species":{"args":[{"prim":["num"]}],"elems":[{"root":"this","steps":["elems"]}],"of":{"root":"this","steps":[]}}}}]"#
        );
        assert_eq!(
            parse_text(
                "{ returns(species(this, indices, args = [prim(num)], elems = [returned(0)])) }"
            )
            .unwrap(),
            r#"[{"returns":{"species":{"args":[{"prim":["num"]}],"elems":[{"root":{"returned":0},"steps":[]}],"indices":true,"of":{"root":"this","steps":[]}}}}]"#
        );
    }

    /// `path(slot)` is the reads and coercions node's getValidatedPath runs,
    /// written out: the same effects as the long form.
    #[test]
    fn path_is_node_get_validated_path() {
        let long = "{ reads(field(arg(0), href), field(arg(0), protocol), field(arg(0), auth), \
            field(arg(0), path), field(arg(0), hostname), field(arg(0), pathname), \
            field(arg(0), constructor), field(arg(0), name), field(field(arg(0), pathname), length), \
            elems(field(arg(0), pathname)), field(field(arg(0), constructor), name), \
            field(field(arg(0), constructor), prototype)); \
            coerce(field(arg(0), pathname), ToPrimitive); coerce(field(arg(0), hostname), ToPrimitive); \
            coerce(field(field(arg(0), constructor), name), ToPrimitive); \
            coerce(field(arg(0), name), ToPrimitive); coerce(arg(0), ShallowInspect); returns(prim(bool)) }";
        assert_eq!(
            parse_text("{ path(arg(0)); returns(prim(bool)) }").unwrap(),
            parse_text(long).unwrap()
        );
        assert!(
            parse_text("{ path(self) }")
                .unwrap_err()
                .contains("path: unknown effect slot `self`")
        );
    }

    #[test]
    fn malformed_declarations_name_what_is_wrong() {
        for (text, needle) in [
            ("{ writes(this) }", "unknown effect `writes(this)`"),
            ("{ reads() }", "reads() names no slot"),
            ("{ reads(self) }", "unknown effect slot `self`"),
            ("{ reads(arg(x)) }", "needs an argument index"),
            ("{ coerce(this, Any) }", "not declarable"),
            ("{ coerce(this, ValueOf) }", "unknown protocol `ValueOf`"),
            ("{ stores(arg(0), this) }", "needs `->`"),
            ("{ stores(fresh(Array.prototype)) }", "needs `->`"),
            ("{ returns(species(this)) }", "takes a slot, args and elems"),
            (
                "{ returns(species(this, elems = [this])) }",
                "expected `args = ...`",
            ),
            ("{ reads(returned(x)) }", "needs an argument index"),
            (
                "{ calls(arg(0), arg(1)) }",
                "requires a callee, receiver and arguments",
            ),
            (
                "{ calls(arg(0), this = undefined, args = []) }",
                "unknown effect slot `undefined`",
            ),
            ("{ returns(prim(int)) }", "unknown primitive kind `int`"),
            ("{ open; reads(this) }", "`open` cannot be combined"),
            ("{ }", "empty block"),
            ("reads(this)", "must be a { verb(..); ... } block"),
        ] {
            let err = parse_text(text).expect_err(text);
            assert!(err.contains(needle), "{text}: {err}");
        }
    }

    /// `fresh(.., fields = {..})` and `native(..)`: own data fields with
    /// their values, the host function a body makes.
    #[test]
    fn fresh_fields_and_native_parse() {
        assert_eq!(
            parse_text("{ returns(fresh(Object.prototype, fields = {isFile: native(\"%FsStatsPredicate%\"), size: prim(num)})) }").unwrap(),
            r#"[{"returns":{"fresh":{"elems":[],"fields":[{"key":"isFile","value":{"native":"%FsStatsPredicate%"}},{"key":"size","value":{"prim":["num"]}}],"proto":"Object.prototype"}}}]"#
        );
        assert_eq!(
            parse_text("{ returns(fresh(Array.prototype, elems = [prim(str)])) }").unwrap(),
            r#"[{"returns":{"fresh":{"elems":[{"prim":["str"]}],"fields":[],"proto":"Array.prototype"}}}]"#
        );
        for (bad, why) in [
            (
                "{ returns(fresh(Object.prototype, fields = {a: prim(num), a: prim(str)})) }",
                "declared twice",
            ),
            (
                "{ returns(fresh(Object.prototype, fields = {a prim(num)})) }",
                "malformed fresh field",
            ),
            (
                "{ returns(fresh(Object.prototype, fields = [a])) }",
                "fields must be",
            ),
            (
                "{ returns(fresh(Object.prototype, slots = [a])) }",
                "slots must be",
            ),
        ] {
            let err = parse_text(bad).unwrap_err();
            assert!(err.contains(why), "{bad}: {err}");
        }
    }

    /// The W1 forms (fetch, AbortController/AbortSignal): `escapes(slot)`,
    /// an internal slot step `islot(slot, name)`, a fresh object's internal
    /// `slots`, a `promise(value, reject = ..)` operand, and a call of a
    /// function the result holds (`calls(islot(result, k), this = result)`).
    #[test]
    fn escapes_islot_slots_and_promise_parse() {
        for (text, json) in [
            (
                "{ escapes(field(arg(1), body)) }",
                r#"[{"escapes":{"root":{"arg":1},"steps":[{"field":"body"}]}}]"#,
            ),
            (
                "{ stores(arg(0) -> islot(islot(this, signal), reason)) }",
                r#"[{"stores":{"dst":{"root":"this","steps":[{"internal":"signal"},{"internal":"reason"}]},"src":{"root":{"arg":0},"steps":[]}}}]"#,
            ),
            (
                "{ returns(islot(this, reason) | prim(undefined)) }",
                r#"[{"returns":{"union":[{"slot":{"root":"this","steps":[{"internal":"reason"}]}},{"prim":["undefined"]}]}}]"#,
            ),
            (
                "{ returns(fresh(AbortSignal.prototype, slots = {reason: arg(0)})) }",
                r#"[{"returns":{"fresh":{"elems":[],"fields":[],"proto":"AbortSignal.prototype","slots":[{"key":"reason","value":{"slot":{"root":{"arg":0},"steps":[]}}}]}}}]"#,
            ),
            (
                "{ returns(promise(fresh(Response.prototype), reject = fresh(TypeError.prototype) | islot(field(arg(1), signal), reason))) }",
                r#"[{"returns":{"promise":{"reject":[{"fresh":{"elems":[],"fields":[],"proto":"TypeError.prototype"}},{"slot":{"root":{"arg":1},"steps":[{"field":"signal"},{"internal":"reason"}]}}],"value":[{"fresh":{"elems":[],"fields":[],"proto":"Response.prototype"}}]}}}]"#,
            ),
            (
                "{ returns(promise(prim(undefined))) }",
                r#"[{"returns":{"promise":{"reject":[],"value":[{"prim":["undefined"]}]}}}]"#,
            ),
            // `throws = host`: the host throws what the call throws (`"host":true`).
            (
                "{ calls(islot(result, onabort), this = result, args = [], throws = host) }",
                r#"[{"calls":{"args":[],"callee":{"root":"result","steps":[{"internal":"onabort"}]},"host":true,"this":{"slot":{"root":"result","steps":[]}}}}]"#,
            ),
            (
                "{ calls(islot(result, onabort), this = result, args = [fresh(Event.prototype)]) }",
                r#"[{"calls":{"args":[{"fresh":{"elems":[],"fields":[],"proto":"Event.prototype"}}],"callee":{"root":"result","steps":[{"internal":"onabort"}]},"host":false,"this":{"slot":{"root":"result","steps":[]}}}}]"#,
            ),
        ] {
            assert_eq!(parse_text(text).unwrap(), json, "{text}");
        }
        for (bad, why) in [
            ("{ escapes() }", "empty effect term"),
            ("{ escapes(arg(0), arg(1)) }", "arg(N)"),
            (
                "{ returns(islot(this)) }",
                "islot(slot, key) takes a slot and a key",
            ),
            (
                "{ returns(promise(reject = prim(undefined))) }",
                "malformed effect term",
            ),
            (
                "{ returns(fresh(Object.prototype, slots = {a: prim(num), a: prim(str)})) }",
                "declared twice",
            ),
        ] {
            let e = parse_text(bad).unwrap_err();
            assert!(e.contains(why), "{bad}: {e}");
        }
    }
}
