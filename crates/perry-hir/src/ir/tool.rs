//! `@tool` declarations from `perry/tools`: class methods an external agent
//! (App Intents, MCP) can call with typed parameters.

use serde_json::{json, Map, Value};

/// One `@tool`-annotated method. The decorators are compile-time only; their
/// object literals are kept verbatim so the manifest carries every field the
/// author wrote (`title`, `description`, `phrases`, `apple`, `mcp`, ...).
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDecl {
    /// Source byte offset of the method: a method lowered twice is one tool.
    pub byte_offset: u32,
    pub class: String,
    pub method: String,
    pub config: Map<String, Value>,
    pub parameters: Vec<ToolParam>,
    /// JSON type of the resolved result (`Promise<T>` reports `T`).
    pub result: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolParam {
    pub name: String,
    pub ty: &'static str,
    pub required: bool,
    /// The `@param({...})` literal, without `required`.
    pub config: Map<String, Value>,
}

impl ToolDecl {
    pub fn to_json(&self) -> Value {
        let mut entry = self.config.clone();
        let parameters = self
            .parameters
            .iter()
            .map(|p| {
                let mut param = p.config.clone();
                param.insert("name".into(), p.name.clone().into());
                param.insert("type".into(), p.ty.into());
                param.insert("required".into(), p.required.into());
                Value::Object(param)
            })
            .collect();
        entry.insert(
            "id".into(),
            format!("{}.{}", self.class, self.method).into(),
        );
        entry.insert("class".into(), self.class.clone().into());
        entry.insert("method".into(), self.method.clone().into());
        entry.insert("parameters".into(), Value::Array(parameters));
        entry.insert("result".into(), json!({ "type": self.result }));
        Value::Object(entry)
    }
}

/// Keys the manifest generates for every tool; a `@tool` literal cannot set them.
pub const TOOL_GENERATED_KEYS: [&str; 5] = ["id", "class", "method", "parameters", "result"];

/// The `--emit-intents` manifest for every tool of a program.
pub fn tools_manifest<'a>(tools: impl IntoIterator<Item = &'a ToolDecl>) -> Value {
    let intents: Vec<Value> = tools.into_iter().map(ToolDecl::to_json).collect();
    json!({ "perry_intents": "1.0", "intents": intents })
}

/// The JSON type a tool parameter or result of HIR type `ty` carries.
pub fn tool_json_type(ty: &crate::types::Type) -> &'static str {
    use crate::types::Type;
    match ty {
        Type::String | Type::StringLiteral(_) => "string",
        Type::Number => "number",
        Type::Int32 => "integer",
        Type::Boolean => "boolean",
        Type::Array(_) | Type::Tuple(_) => "array",
        Type::Object(_) => "object",
        Type::Void => "void",
        Type::Promise(inner) => tool_json_type(inner),
        Type::Union(members) => {
            let mut kinds = members
                .iter()
                .filter(|m| !matches!(m, Type::Void | Type::Null))
                .map(tool_json_type);
            match (kinds.next(), kinds.next()) {
                (Some(kind), None) => kind,
                _ => "any",
            }
        }
        _ => "any",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Type;

    #[test]
    fn optional_and_promise_types_reduce_to_their_value() {
        let optional = Type::Union(vec![Type::String, Type::Void]);
        assert_eq!(tool_json_type(&optional), "string");
        assert_eq!(
            tool_json_type(&Type::Promise(Box::new(Type::Number))),
            "number"
        );
        let mixed = Type::Union(vec![Type::String, Type::Number]);
        assert_eq!(tool_json_type(&mixed), "any");
    }
}
