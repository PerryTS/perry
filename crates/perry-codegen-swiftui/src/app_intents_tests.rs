use super::emit_app_intents;
use perry_hir::ir::{ToolDecl, ToolParam};
use serde_json::{json, Map, Value};

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

fn param(name: &str, ty: &'static str, required: bool, config: Value) -> ToolParam {
    ToolParam {
        name: name.into(),
        ty,
        required,
        nullable: false,
        config: object(config),
    }
}

fn tool(
    class: &str,
    method: &str,
    config: Value,
    parameters: Vec<ToolParam>,
    result: &'static str,
) -> ToolDecl {
    ToolDecl {
        byte_offset: 0,
        is_static: false,
        class: class.into(),
        method: method.into(),
        config: object(config),
        parameters,
        result,
        result_nullable: false,
    }
}

fn git() -> ToolDecl {
    tool(
        "GitTools",
        "runGit",
        json!({
            "title": "Run \"Git\"",
            "description": "Runs git",
            "phrases": [
                "Run git in \\(.applicationName)",
                "run git \\(.command) in \\(.applicationName)",
                "run git"
            ],
        }),
        vec![
            param("command", "string", true, json!({ "title": "Command" })),
            param("depth", "integer", false, json!({})),
        ],
        "string",
    )
}

#[test]
fn a_tool_becomes_an_app_intent_that_dispatches_by_id() {
    let swift = emit_app_intents([&git()]).unwrap();
    for expected in [
        "struct GitToolsRunGitIntent: AppIntent {",
        r#"static let title: LocalizedStringResource = "Run \"Git\"""#,
        r#"static let description = IntentDescription("Runs git")"#,
        "@Parameter(title: \"Command\")\n    var `command`: String\n",
        "@Parameter(title: \"depth\")\n    var `depth`: Int?\n",
        "func perform() async throws -> some IntentResult & ReturnsValue<String> {",
        "args[\"command\"] = self.`command`",
        "if let value = self.`depth` { args[\"depth\"] = value }",
        "let result = try perryToolCall(\"GitTools.runGit\", args)",
        "guard let value = result as? String else {",
    ] {
        assert!(swift.contains(expected), "missing {expected:?} in\n{swift}");
    }
}

#[test]
fn only_phrases_that_name_just_the_app_become_shortcuts() {
    let swift = emit_app_intents([&git()]).unwrap();
    assert!(
        swift.contains(
            r#"AppShortcut(intent: GitToolsRunGitIntent(), phrases: ["Run git in \(.applicationName)"])"#
        ),
        "{swift}"
    );
    let quiet = tool("A", "b", json!({}), Vec::new(), "void");
    let swift = emit_app_intents([&quiet]).unwrap();
    assert!(!swift.contains("AppShortcutsProvider"), "{swift}");
    assert!(swift.contains(
        "let args: [String: Any] = [:]\n        _ = try perryToolCall(\"A.b\", args)\n        return .result()"
    ));
}

#[test]
fn a_tool_app_intents_cannot_carry_is_an_error() {
    let object_param = tool(
        "A",
        "b",
        json!({}),
        vec![param("x", "object", true, json!({}))],
        "any",
    );
    let err = emit_app_intents([&object_param]).unwrap_err().to_string();
    assert_eq!(
        err,
        "`A.b`: parameter `x` of type `object` has no App Intents type"
    );
    let twice = [
        tool("A", "b", json!({}), Vec::new(), "void"),
        tool("A", "b", json!({}), Vec::new(), "void"),
    ];
    let err = emit_app_intents(&twice).unwrap_err().to_string();
    assert_eq!(err, "`A.b`: two tools share the App Intent `ABIntent`");
    let unicode = tool("Ü", "b", json!({}), Vec::new(), "void");
    let err = emit_app_intents([&unicode]).unwrap_err().to_string();
    assert_eq!(err, "`Ü.b`: `ÜBIntent` is not a Swift type name");
}

#[test]
fn a_parameter_named_like_the_local_dictionary_is_read_from_self() {
    let shadow = tool(
        "A",
        "b",
        json!({}),
        vec![
            param("args", "string", true, json!({})),
            param("value", "string", false, json!({})),
        ],
        "void",
    );
    let swift = emit_app_intents([&shadow]).unwrap();
    assert!(swift.contains("args[\"args\"] = self.`args`"), "{swift}");
    assert!(
        swift.contains("if let value = self.`value` { args[\"value\"] = value }"),
        "{swift}"
    );
}

#[test]
fn a_parameter_that_cannot_be_a_property_is_an_error() {
    for name in ["perform", "$x"] {
        let bad = tool(
            "A",
            "b",
            json!({}),
            vec![param(name, "string", true, json!({}))],
            "void",
        );
        let err = emit_app_intents([&bad]).unwrap_err().to_string();
        assert_eq!(
            err,
            format!("`A.b`: parameter `{name}` cannot be an App Intent property")
        );
    }
}

#[test]
fn a_nullable_result_is_an_optional_value() {
    let mut maybe = tool("A", "b", json!({}), Vec::new(), "string");
    maybe.result_nullable = true;
    let swift = emit_app_intents([&maybe]).unwrap();
    assert!(
        swift.contains("some IntentResult & ReturnsValue<String?>"),
        "{swift}"
    );
    assert!(
        swift.contains("if result is NSNull {\n            value = nil\n        }"),
        "{swift}"
    );
}

#[test]
fn a_schema_replaces_the_app_intent_conformance() {
    let search = tool(
        "Notes",
        "find",
        json!({ "title": "Find", "apple": { "schema": "system.search" } }),
        vec![param("query", "string", true, json!({ "title": "Query" }))],
        "void",
    );
    let swift = emit_app_intents([&search]).unwrap();
    for expected in [
        "@AppIntent(schema: .system.search)\nstruct NotesFindIntent {",
        "@Parameter(title: \"Query\")\n    var `criteria`: StringSearchCriteria\n",
        "args[\"query\"] = self.`criteria`.term",
    ] {
        assert!(swift.contains(expected), "missing {expected:?} in\n{swift}");
    }
    let flip = tool(
        "Camera",
        "flip",
        json!({ "apple": { "schema": "camera.switchDevice" } }),
        vec![param("id", "string", false, json!({}))],
        "void",
    );
    let swift = emit_app_intents([&flip]).unwrap();
    assert!(
        swift.contains("@AppIntent(schema: .camera.switchDevice)\nstruct CameraFlipIntent {"),
        "{swift}"
    );
    assert!(swift.contains("var `id`: String?"), "{swift}");
}

#[test]
fn a_search_parameter_of_any_name_becomes_criteria() {
    for name in ["perform", "$query"] {
        let search = tool(
            "A",
            "b",
            json!({ "apple": { "schema": "system.search" } }),
            vec![param(name, "string", true, json!({}))],
            "void",
        );
        let swift = emit_app_intents([&search]).unwrap();
        assert!(
            swift.contains("var `criteria`: StringSearchCriteria"),
            "{swift}"
        );
        assert!(
            swift.contains(&format!("args[\"{name}\"] = self.`criteria`.term")),
            "{swift}"
        );
    }
}
