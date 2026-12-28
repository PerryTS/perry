//! `@tool` declarations from `perry/tools`: class methods an external agent
//! (App Intents, MCP) can call with typed parameters.

use serde_json::{Map, Value, json};

/// One `@tool`-annotated method. The decorators are compile-time only; their
/// object literals are kept verbatim so the manifest carries every field the
/// author wrote (`title`, `description`, `phrases`, `apple`, `mcp`, ...).
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDecl {
    /// Source byte offset of the method: a method lowered twice is one tool.
    pub byte_offset: u32,
    pub is_static: bool,
    pub class: String,
    pub method: String,
    pub config: Map<String, Value>,
    pub parameters: Vec<ToolParam>,
    /// JSON type of the resolved result (`Promise<T>` reports `T`).
    pub result: &'static str,
    /// The result type admits `null` or `undefined`, which a call reports as `null`.
    pub result_nullable: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolParam {
    pub name: String,
    pub ty: &'static str,
    pub required: bool,
    /// The type admits `null`; only the MCP schema reports it, as `ty` stays
    /// the manifest's single type name.
    pub nullable: bool,
    /// The `@param({...})` literal, without `required`.
    pub config: Map<String, Value>,
}

/// The schema whose one parameter is a search term.
pub const APPLE_SEARCH_SCHEMA: &str = "system.search";

/// The Apple assistant schemas a tool can fill. Every other schema requires
/// parameters or results of entity and enum types a tool cannot declare.
const APPLE_SCHEMAS: [&str; 4] = [
    APPLE_SEARCH_SCHEMA,
    "camera.switchDevice",
    "camera.stopCapture",
    "journal.createAudioEntry",
];

impl ToolDecl {
    /// The assistant schema `apple.schema` opts into, checked against the
    /// rules `appintentsmetadataprocessor` applies to its parameters.
    pub fn apple_schema(&self) -> Result<Option<&str>, String> {
        let apple = self.config.get("apple");
        let Some(schema) = apple.and_then(|a| a.get("schema")) else {
            return Ok(None);
        };
        let Some(schema) = schema.as_str() else {
            return Err("`apple.schema` must be a string".into());
        };
        if !APPLE_SCHEMAS.contains(&schema) {
            return Err(format!(
                "`apple.schema` `{schema}` is not supported; use one of {}",
                APPLE_SCHEMAS.join(", ")
            ));
        }
        if schema == APPLE_SEARCH_SCHEMA {
            if !matches!(self.parameters.as_slice(), [p] if p.required && p.ty == "string") {
                return Err(format!(
                    "`apple.schema` `{schema}` takes one required string parameter"
                ));
            }
        } else if let Some(p) = self.parameters.iter().find(|p| p.required) {
            return Err(format!(
                "`apple.schema` `{schema}` takes no parameters of its own, so parameter `{}` must be optional",
                p.name
            ));
        }
        // One `AppShortcutsProvider` serves every OS version, and it cannot
        // name an intent newer than itself.
        let phrases = apple
            .and_then(|a| a.get("phrases"))
            .or_else(|| self.config.get("phrases"))
            .and_then(Value::as_array);
        if phrases.is_some_and(|p| !p.is_empty()) {
            return Err(
                "a tool with `apple.schema` cannot have `phrases`; set `apple.phrases` to `[]`"
                    .into(),
            );
        }
        Ok(Some(schema))
    }

    /// String `key` from the `mcp` override object, else the top-level one.
    fn mcp_field(&self, key: &str) -> Option<&str> {
        self.config
            .get("mcp")
            .and_then(|mcp| mcp.get(key))
            .and_then(Value::as_str)
            .or_else(|| self.config.get(key).and_then(Value::as_str))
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
/// object overrides its top-level `title` and `description`; metadata that is
/// not a string is left out. Errors name a tool whose MCP name is invalid or
/// taken.
pub fn tools_mcp_schema<'a>(
    tools: impl IntoIterator<Item = &'a ToolDecl>,
) -> Result<Value, String> {
    let mut names = std::collections::HashSet::new();
    let mut out = Vec::new();
    for tool in tools {
        // `-` cannot occur in an identifier, so `A_B.c` and `A.B_c` stay apart.
        let name = format!("{}-{}", tool.class, tool.method);
        let valid = name.len() <= 64
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if !valid {
            return Err(format!(
                "`{}.{}`: MCP tool name `{name}` must be at most 64 of [A-Za-z0-9_-]",
                tool.class, tool.method
            ));
        }
        if !names.insert(name.clone()) {
            return Err(format!("two tools share the MCP name `{name}`"));
        }
        let mut properties = Map::new();
        for p in &tool.parameters {
            let mut schema = Map::new();
            if !matches!(p.ty, "any" | "void") {
                let ty = if p.nullable {
                    json!([p.ty, "null"])
                } else {
                    p.ty.into()
                };
                schema.insert("type".into(), ty);
            }
            for key in ["title", "description"] {
                if let Some(v) = p.config.get(key).filter(|v| v.is_string()) {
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
        let mut entry = Map::new();
        entry.insert("name".into(), name.into());
        for key in ["title", "description"] {
            if let Some(v) = tool.mcp_field(key) {
                entry.insert(key.into(), v.into());
            }
        }
        entry.insert(
            "inputSchema".into(),
            json!({ "type": "object", "properties": properties, "required": required }),
        );
        out.push(Value::Object(entry));
    }
    Ok(json!({ "tools": out }))
}

/// `s` on one line: Markdown output keeps one block per field.
fn one_line(s: &str) -> String {
    s.split(['\r', '\n'])
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The `--intents-format markdown` output: one section per tool. Titles and
/// descriptions are written on one line, and a description cannot open a
/// heading.
pub fn tools_markdown<'a>(tools: impl IntoIterator<Item = &'a ToolDecl>) -> String {
    let text = |v: Option<&Value>| one_line(v.and_then(Value::as_str).unwrap_or(""));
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
            let escape = if description.starts_with('#') {
                "\\"
            } else {
                ""
            };
            out += &format!("{escape}{description}\n\n");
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

/// Whether a tool result of HIR type `ty` may be `null` or `undefined`.
pub fn tool_result_nullable(ty: &crate::types::Type) -> bool {
    use crate::types::Type;
    match ty {
        Type::Promise(inner) => tool_result_nullable(inner),
        Type::Union(members) => members.iter().any(|m| matches!(m, Type::Null | Type::Void)),
        Type::Null => true,
        _ => false,
    }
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
            is_static: false,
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
                    nullable: false,
                    config: obj(json!({ "title": "Command" })),
                },
                ToolParam {
                    name: "extra".into(),
                    ty: "any",
                    required: false,
                    nullable: false,
                    config: Map::new(),
                },
            ],
            result: "string",
            result_nullable: false,
        }
    }

    #[test]
    fn the_three_formats_describe_the_same_tool() {
        let tool = git_tool();
        let manifest = tools_manifest([&tool]);
        assert_eq!(manifest["intents"][0]["id"], "GitTools.runGit");

        assert_eq!(
            tools_mcp_schema([&tool]).unwrap(),
            json!({ "tools": [{
                "name": "GitTools-runGit",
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

    #[test]
    fn mcp_schemas_are_valid_json_schema_with_string_metadata() {
        let mut tool = git_tool();
        tool.parameters[0].nullable = true;
        tool.parameters[0]
            .config
            .insert("description".into(), json!(3));
        tool.parameters[1].ty = "void";
        tool.config.insert("title".into(), Value::Null);
        tool.config
            .insert("mcp".into(), json!({ "description": false }));
        let schema = tools_mcp_schema([&tool]).unwrap();
        let entry = &schema["tools"][0];
        assert_eq!(entry.get("title"), None);
        assert_eq!(entry["description"], "Run a git command");
        let props = &entry["inputSchema"]["properties"];
        assert_eq!(
            props["command"],
            json!({ "type": ["string", "null"], "title": "Command" })
        );
        assert_eq!(props["extra"], json!({}));
        assert_eq!(tools_manifest([&tool])["intents"][0]["title"], Value::Null);
    }

    #[test]
    fn mcp_names_never_collide_or_break_the_client_pattern() {
        let (mut a, mut b) = (git_tool(), git_tool());
        (a.class, a.method) = ("A_B".into(), "c".into());
        (b.class, b.method) = ("A".into(), "B_c".into());
        let names = tools_mcp_schema([&a, &b]).unwrap();
        assert_eq!(names["tools"][0]["name"], "A_B-c");
        assert_eq!(names["tools"][1]["name"], "A-B_c");
        let err = tools_mcp_schema([&a, &a.clone()]).unwrap_err();
        assert!(err.contains("share the MCP name `A_B-c`"), "{err}");
        b.class = "$B".into();
        assert!(
            tools_mcp_schema([&b])
                .unwrap_err()
                .contains("[A-Za-z0-9_-]")
        );
    }

    #[test]
    fn markdown_keeps_one_section_per_tool_whatever_the_line_breaks() {
        let mut tool = git_tool();
        tool.config.insert("title".into(), "Run\r\nGit".into());
        tool.config
            .insert("description".into(), "# Runs git.\n## Hidden\rmore".into());
        tool.parameters[0]
            .config
            .insert("title".into(), "First\nSecond|x".into());
        let md = tools_markdown([&tool]);
        assert!(md.contains("\n## Run Git\n"), "{md}");
        assert!(md.contains("\n\\# Runs git. ## Hidden more\n"), "{md}");
        assert!(md.contains("| yes | First Second\\|x |\n"), "{md}");
        assert_eq!(md.matches("\n## ").count(), 1, "{md}");
    }
}
