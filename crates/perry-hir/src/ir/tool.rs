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
    /// `key` from the `mcp` override object, else the top-level field.
    fn mcp_field(&self, key: &str) -> Option<&Value> {
        self.config
            .get("mcp")
            .and_then(|mcp| mcp.get(key))
            .or_else(|| self.config.get(key))
    }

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

/// The `--intents-format mcp` output: a `tools/list` result. A tool's `mcp`
/// object overrides its top-level `title` and `description`.
pub fn tools_mcp_schema<'a>(tools: impl IntoIterator<Item = &'a ToolDecl>) -> Value {
    let tools: Vec<Value> = tools
        .into_iter()
        .map(|tool| {
            let mut properties = Map::new();
            for p in &tool.parameters {
                let mut schema = Map::new();
                if p.ty != "any" {
                    schema.insert("type".into(), p.ty.into());
                }
                for key in ["title", "description"] {
                    if let Some(v) = p.config.get(key) {
                        schema.insert(key.into(), v.clone());
                    }
                }
                properties.insert(p.name.clone(), Value::Object(schema));
            }
            let required: Vec<&str> = tool
                .parameters
                .iter()
                .filter(|p| p.required)
                .map(|p| p.name.as_str())
                .collect();
            // MCP clients accept only `[A-Za-z0-9_-]` in a tool name.
            let mut entry = Map::new();
            entry.insert(
                "name".into(),
                format!("{}_{}", tool.class, tool.method).into(),
            );
            for key in ["title", "description"] {
                if let Some(v) = tool.mcp_field(key) {
                    entry.insert(key.into(), v.clone());
                }
            }
            entry.insert(
                "inputSchema".into(),
                json!({ "type": "object", "properties": properties, "required": required }),
            );
            Value::Object(entry)
        })
        .collect();
    json!({ "tools": tools })
}

/// The `--intents-format markdown` output: one section per tool.
pub fn tools_markdown<'a>(tools: impl IntoIterator<Item = &'a ToolDecl>) -> String {
    let text = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").to_string();
    let cell = |s: String| s.replace('|', "\\|");
    let mut out = String::from("# Tools\n");
    let mut any = false;
    for tool in tools {
        any = true;
        let id = format!("{}.{}", tool.class, tool.method);
        let title = text(tool.config.get("title"));
        let heading = if title.is_empty() { &id } else { &title };
        out += &format!("\n## {heading}\n\n`{id}` returns `{}`.\n\n", tool.result);
        let description = text(tool.config.get("description"));
        if !description.is_empty() {
            out += &format!("{description}\n\n");
        }
        if tool.parameters.is_empty() {
            out += "No parameters.\n";
            continue;
        }
        out += "| Parameter | Type | Required | Title |\n|---|---|---|---|\n";
        for p in &tool.parameters {
            let required = if p.required { "yes" } else { "no" };
            let title = cell(text(p.config.get("title")));
            out += &format!("| `{}` | `{}` | {required} | {title} |\n", p.name, p.ty);
        }
    }
    if !any {
        out += "\nNo tools.\n";
    }
    out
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

    fn git_tool() -> ToolDecl {
        let obj = |v: Value| v.as_object().unwrap().clone();
        ToolDecl {
            byte_offset: 0,
            class: "GitTools".into(),
            method: "runGit".into(),
            config: obj(json!({
                "title": "Run Git",
                "description": "Run a git command",
                "phrases": ["run git"],
                "mcp": { "description": "Run any git command | verbatim" },
            })),
            parameters: vec![
                ToolParam {
                    name: "command".into(),
                    ty: "string",
                    required: true,
                    config: obj(json!({ "title": "Command" })),
                },
                ToolParam {
                    name: "extra".into(),
                    ty: "any",
                    required: false,
                    config: Map::new(),
                },
            ],
            result: "string",
        }
    }

    #[test]
    fn the_three_formats_describe_the_same_tool() {
        let tool = git_tool();
        let manifest = tools_manifest([&tool]);
        assert_eq!(manifest["intents"][0]["id"], "GitTools.runGit");

        assert_eq!(
            tools_mcp_schema([&tool]),
            json!({ "tools": [{
                "name": "GitTools_runGit",
                "title": "Run Git",
                "description": "Run any git command | verbatim",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "title": "Command" },
                        "extra": {},
                    },
                    "required": ["command"],
                },
            }]})
        );

        assert_eq!(
            tools_markdown([&tool]),
            "# Tools\n\n## Run Git\n\n`GitTools.runGit` returns `string`.\n\n\
             Run a git command\n\n\
             | Parameter | Type | Required | Title |\n|---|---|---|---|\n\
             | `command` | `string` | yes | Command |\n\
             | `extra` | `any` | no |  |\n"
        );
    }

    #[test]
    fn markdown_escapes_table_cells_and_lists_parameterless_tools() {
        let mut tool = git_tool();
        tool.parameters.truncate(1);
        tool.parameters[0]
            .config
            .insert("title".into(), "a|b".into());
        assert!(tools_markdown([&tool]).contains("| yes | a\\|b |"));
        tool.parameters.clear();
        assert!(tools_markdown([&tool]).contains("No parameters.\n"));
        assert_eq!(tools_markdown([]), "# Tools\n\nNo tools.\n");
    }
}
