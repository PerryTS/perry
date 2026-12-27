//! `@tool` / `@param` from `perry/tools`: compile-time annotations read into
//! `ToolDecl`s. They never run, so `lower_decorators` drops them.

use anyhow::{Result, anyhow, bail};
use serde_json::{Map, Value};
use swc_ecma_ast as ast;

use super::LoweringContext;
use crate::ir::{TOOL_GENERATED_KEYS, ToolDecl, ToolParam, tool_json_type};
use crate::lower_types::{extract_param_type_with_ctx, extract_ts_type_with_ctx};
use crate::types::Type;

const TOOLS_MODULE: &str = "perry/tools";

/// The `perry/tools` export `dec` names (`tool`, `param`, `appIntent`).
fn tools_export<'a>(ctx: &'a LoweringContext, dec: &'a ast::Decorator) -> Option<&'a str> {
    let callee = match dec.expr.as_ref() {
        ast::Expr::Call(call) => match &call.callee {
            ast::Callee::Expr(callee) => callee.as_ref(),
            _ => return None,
        },
        expr => expr,
    };
    match callee {
        ast::Expr::Ident(ident) => {
            let local = ident.sym.as_ref();
            match ctx.lookup_native_module(local)? {
                (TOOLS_MODULE, method) => Some(method.unwrap_or(local)),
                _ => None,
            }
        }
        // `import * as tools from "perry/tools"; @tools.tool(...)`
        ast::Expr::Member(member) => {
            let (ast::Expr::Ident(ns), ast::MemberProp::Ident(prop)) =
                (member.obj.as_ref(), &member.prop)
            else {
                return None;
            };
            match ctx.lookup_native_module(ns.sym.as_ref())? {
                (TOOLS_MODULE, None) => Some(prop.sym.as_ref()),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Binds a `perry/tools` import before statement lowering, so a class above
/// the import still sees its annotations as compile-time ones.
pub(crate) fn pre_register_tools_import(
    ctx: &mut LoweringContext,
    import: &ast::ImportDecl,
    source: &str,
) {
    if source != TOOLS_MODULE || import.type_only {
        return;
    }
    for specifier in &import.specifiers {
        let (local, method) = match specifier {
            ast::ImportSpecifier::Named(named) if !named.is_type_only => {
                let imported = match &named.imported {
                    Some(ast::ModuleExportName::Ident(i)) => i.sym.to_string(),
                    Some(ast::ModuleExportName::Str(s)) => {
                        s.value.as_str().unwrap_or_default().to_string()
                    }
                    None => named.local.sym.to_string(),
                };
                (named.local.sym.to_string(), Some(imported))
            }
            ast::ImportSpecifier::Namespace(ns) => (ns.local.sym.to_string(), None),
            _ => continue,
        };
        ctx.register_native_module(local, TOOLS_MODULE.to_string(), method);
    }
}

pub(crate) fn is_tools_annotation(ctx: &LoweringContext, dec: &ast::Decorator) -> bool {
    tools_export(ctx, dec).is_some()
}

/// The object literal `@name({...})` passes, as JSON; empty for a bare `@name`.
fn annotation_config(dec: &ast::Decorator, what: &str) -> Result<Map<String, Value>> {
    let ast::Expr::Call(call) = dec.expr.as_ref() else {
        return Ok(Map::new());
    };
    match call.args.as_slice() {
        [] => Ok(Map::new()),
        [arg] if arg.spread.is_none() => match literal_json(&arg.expr) {
            Some(Value::Object(config)) => Ok(config),
            _ => bail!("{what}: the argument must be an object literal of literal values"),
        },
        _ => bail!("{what}: takes one object literal argument"),
    }
}

fn literal_json(expr: &ast::Expr) -> Option<Value> {
    Some(match expr {
        ast::Expr::Paren(p) => return literal_json(&p.expr),
        ast::Expr::Lit(ast::Lit::Str(s)) => s.value.as_str()?.into(),
        ast::Expr::Lit(ast::Lit::Num(n)) => serde_json::Number::from_f64(n.value)?.into(),
        ast::Expr::Unary(u) if u.op == ast::UnaryOp::Minus => match u.arg.as_ref() {
            ast::Expr::Lit(ast::Lit::Num(n)) => serde_json::Number::from_f64(-n.value)?.into(),
            _ => return None,
        },
        ast::Expr::Lit(ast::Lit::Bool(b)) => b.value.into(),
        ast::Expr::Lit(ast::Lit::Null(_)) => Value::Null,
        ast::Expr::Tpl(tpl) if tpl.exprs.is_empty() => {
            tpl.quasis.first()?.cooked.as_ref()?.as_str()?.into()
        }
        ast::Expr::Bin(bin) if bin.op == ast::BinaryOp::Add => {
            match (literal_json(&bin.left)?, literal_json(&bin.right)?) {
                (Value::String(l), Value::String(r)) => (l + &r).into(),
                _ => return None,
            }
        }
        ast::Expr::Array(arr) => arr
            .elems
            .iter()
            .map(|e| match e {
                Some(e) if e.spread.is_none() => literal_json(&e.expr),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?
            .into(),
        ast::Expr::Object(obj) => {
            let mut map = Map::new();
            for prop in &obj.props {
                let ast::PropOrSpread::Prop(prop) = prop else {
                    return None;
                };
                let ast::Prop::KeyValue(kv) = prop.as_ref() else {
                    return None;
                };
                let key = match &kv.key {
                    ast::PropName::Ident(i) => i.sym.to_string(),
                    ast::PropName::Str(s) => s.value.as_str()?.to_string(),
                    _ => return None,
                };
                map.insert(key, literal_json(&kv.value)?);
            }
            map.into()
        }
        _ => return None,
    })
}

/// Records `method` in `ctx.tools` when it carries `@tool` (or `@appIntent`).
pub(crate) fn lower_tool_decl(
    ctx: &mut LoweringContext,
    method: &ast::ClassMethod,
    name: &str,
) -> Result<()> {
    let Some(dec) = method
        .function
        .decorators
        .iter()
        .find(|d| matches!(tools_export(ctx, d), Some("tool" | "appIntent")))
    else {
        return Ok(());
    };
    let byte_offset = method.span.lo.0;
    if ctx.tools.iter().any(|t| t.byte_offset == byte_offset) {
        return Ok(());
    }
    let class = ctx
        .current_class
        .clone()
        .ok_or_else(|| anyhow!("`@tool` on `{name}` outside a class"))?;
    let what = format!("`@tool` on `{class}.{name}`");
    let config = annotation_config(dec, &what)?;
    if let Some(key) = TOOL_GENERATED_KEYS
        .iter()
        .find(|k| config.contains_key(**k))
    {
        bail!("{what}: `{key}` is generated by the manifest and cannot be set");
    }

    let mut parameters = Vec::new();
    let mut promise = None;
    for param in &method.function.params {
        let (ident, has_default) = match &param.pat {
            ast::Pat::Ident(b) => (b, false),
            ast::Pat::Assign(a) => match a.left.as_ref() {
                ast::Pat::Ident(b) => (b, true),
                _ => bail!("{what}: parameters must be plain identifiers"),
            },
            _ => bail!("{what}: parameters must be plain identifiers"),
        };
        let mut param_config = match param
            .decorators
            .iter()
            .find(|d| tools_export(ctx, d) == Some("param"))
        {
            Some(d) => annotation_config(d, &what)?,
            None => Map::new(),
        };
        let required = match param_config.remove("required") {
            None => true,
            Some(Value::Bool(b)) => b,
            Some(_) => bail!("{what}: `@param` `required` must be a boolean"),
        };
        let ty = extract_param_type_with_ctx(&param.pat, Some(ctx));
        let is_promise = |ty: &Type| matches!(ty, Type::Promise(_));
        if is_promise(&ty) || matches!(&ty, Type::Union(members) if members.iter().any(is_promise))
        {
            promise = Some(ident.id.sym.to_string());
        }
        parameters.push(ToolParam {
            name: ident.id.sym.to_string(),
            ty: tool_json_type(&ty),
            nullable: matches!(&ty, Type::Null)
                || matches!(&ty, Type::Union(members) if members.contains(&Type::Null)),
            required: required && !ident.id.optional && !has_default,
            config: param_config,
        });
    }
    let (result, result_nullable) = match &method.function.return_type {
        Some(ann) => {
            let ty = extract_ts_type_with_ctx(&ann.type_ann, Some(ctx));
            (tool_json_type(&ty), crate::ir::tool_result_nullable(&ty))
        }
        None => ("any", false),
    };
    let tool = ToolDecl {
        byte_offset,
        is_static: method.is_static,
        class,
        method: name.to_string(),
        config,
        parameters,
        result,
        result_nullable,
    };
    let schema = tool.apple_schema().map_err(|e| anyhow!("{what}: {e}"))?;
    // `ToolParam::ty` reports the type a promise resolves to.
    if let (Some(schema), Some(name)) = (schema, promise) {
        bail!(
            "{what}: `apple.schema` `{schema}` passes plain values, so parameter `{name}` cannot be a promise"
        );
    }
    ctx.tools.push(tool);
    Ok(())
}

/// The statements registering `tools` with the runtime dispatch table, run
/// right after the module-level statement that defined their classes, as a
/// decorator would run.
pub(crate) fn tool_registrations(
    tools: &[ToolDecl],
    defined: &[crate::ir::Class],
) -> Result<Vec<crate::ir::Stmt>> {
    use crate::ir::{Expr, Stmt};
    tools
        .iter()
        .map(|tool| {
            if !defined.iter().any(|c| c.name == tool.class) {
                bail!(
                    "`@tool` on `{}.{}`: the class must be declared at module level",
                    tool.class,
                    tool.method
                );
            }
            let params: Vec<&str> = tool.parameters.iter().map(|p| p.name.as_str()).collect();
            // A name MCP cannot carry leaves the tool out of `--mcp-server`.
            let mcp = crate::ir::tools_mcp_schema([tool])
                .map(|schema| schema["tools"][0].to_string())
                .unwrap_or_default();
            Ok(Stmt::Expr(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::ExternFuncRef {
                    name: "js_perry_tool_register".to_string(),
                    param_types: Vec::new(),
                    return_type: Type::Any,
                }),
                args: vec![
                    Expr::String(format!("{}.{}", tool.class, tool.method)),
                    Expr::ClassRef(tool.class.clone()),
                    Expr::String(tool.method.clone()),
                    Expr::String(params.join(",")),
                    Expr::Bool(tool.is_static),
                    Expr::String(mcp),
                ],
                type_args: Vec::new(),
                byte_offset: tool.byte_offset,
                callee_text: None,
            }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::lower::expr_function::closure_type_params_tests::lower_src;
    use serde_json::json;

    #[test]
    fn tool_methods_become_manifest_entries_and_never_run() {
        let module = lower_src(
            r#"
import { tool as t, param } from "perry/tools";
class GitTools {
  @t({ title: "Run Git", phrases: ["run git"], mcp: { description: "a " + `b` } })
  async runGit(
    @param({ title: "Command" }) command: string,
    @param({ title: "Path", required: false }) repoPath?: string,
    depth = 1,
  ): Promise<string> {
    return command;
  }
  plain(x: number) { return x; }
}
"#,
        );
        let entries: Vec<_> = module.tools.iter().map(|t| t.to_json()).collect();
        assert_eq!(
            entries,
            [json!({
                "id": "GitTools.runGit",
                "class": "GitTools",
                "method": "runGit",
                "title": "Run Git",
                "phrases": ["run git"],
                "mcp": { "description": "a b" },
                "parameters": [
                    { "name": "command", "title": "Command", "type": "string", "required": true },
                    { "name": "repoPath", "title": "Path", "type": "string", "required": false },
                    { "name": "depth", "type": "any", "required": false },
                ],
                "result": { "type": "string" },
            })]
        );
        let run_git = module.classes[0]
            .methods
            .iter()
            .find(|m| m.name == "runGit")
            .unwrap();
        assert!(run_git.decorators.is_empty());
        assert!(run_git.params.iter().all(|p| p.decorators.is_empty()));
    }

    fn manifest(src: &str) -> Vec<serde_json::Value> {
        lower_src(src).tools.iter().map(|t| t.to_json()).collect()
    }

    fn lowering_error(src: &str) -> String {
        let src = src.to_string();
        std::thread::Builder::new()
            .stack_size(32 * 1024 * 1024)
            .spawn(move || {
                let mut cache = perry_diagnostics::SourceCache::new();
                let parsed = perry_parser::parse_typescript_with_cache(&src, "test.ts", &mut cache)
                    .expect("parse should succeed");
                match crate::lower_module(&parsed.module, "test", "test.ts") {
                    Ok(_) => panic!("lowering should fail"),
                    Err(e) => e.to_string(),
                }
            })
            .expect("spawn")
            .join()
            .expect("lowering thread panicked")
    }

    #[test]
    fn the_source_parameter_name_wins_over_a_param_name_field() {
        let entries = manifest(
            r#"
import { tool, param } from "perry/tools";
class C { @tool({}) run(@param({ name: 123 }) command: string) {} }
"#,
        );
        assert_eq!(entries[0]["parameters"][0]["name"], "command");
    }

    #[test]
    fn generated_keys_and_extra_arguments_are_compile_errors() {
        let err = lowering_error(
            r#"
import { tool } from "perry/tools";
class C { @tool({ id: "custom" }) run() {} }
"#,
        );
        assert!(err.contains("`id` is generated"), "{err}");
        let err = lowering_error(
            r#"
import { tool, param } from "perry/tools";
class C { @tool({}) run(@param({}, 1) x: string) {} }
"#,
        );
        assert!(err.contains("takes one object literal argument"), "{err}");
    }

    #[test]
    fn a_schema_its_tool_cannot_fill_is_a_compile_error() {
        for (config, params, expected) in [
            (r#"schema: "browser.createTab""#, "", "is not supported"),
            ("schema: 1", "", "must be a string"),
            (
                r#"schema: "system.search""#,
                "",
                "takes one required string",
            ),
            (
                r#"schema: "system.search""#,
                "q: number",
                "takes one required string",
            ),
            (
                r#"schema: "system.search""#,
                "q?: string",
                "takes one required string",
            ),
            (
                r#"schema: "system.search""#,
                "q: string, n?: number",
                "takes one required string",
            ),
            (
                r#"schema: "system.search""#,
                "q: Promise<string>",
                "parameter `q` cannot be a promise",
            ),
            (
                r#"schema: "camera.switchDevice""#,
                "id?: Promise<string>",
                "parameter `id` cannot be a promise",
            ),
            (
                r#"schema: "camera.switchDevice""#,
                "id: string",
                "parameter `id` must be optional",
            ),
            (
                r#"schema: "system.search", phrases: ["Search \\(.applicationName)"]"#,
                "q: string",
                "cannot have `phrases`",
            ),
        ] {
            let err = lowering_error(&format!(
                r#"
import {{ tool }} from "perry/tools";
class C {{ @tool({{ apple: {{ {config} }} }}) run({params}) {{}} }}
"#
            ));
            assert!(err.contains("`@tool` on `C.run`"), "{err}");
            assert!(err.contains(expected), "{config} ({params}): {err}");
        }
    }

    #[test]
    fn a_schema_its_tool_fills_is_accepted() {
        let entries = manifest(
            r#"
import { tool } from "perry/tools";
class C {
  @tool({ apple: { schema: "system.search" } }) find(query: string) {}
  @tool({ phrases: ["x"], apple: { schema: "camera.switchDevice", phrases: [] } }) flip(id?: string) {}
}
"#,
        );
        assert_eq!(entries[0]["apple"]["schema"], "system.search");
        assert_eq!(entries[1]["apple"]["schema"], "camera.switchDevice");
    }

    #[test]
    fn a_method_lowered_twice_is_one_tool() {
        let entries = manifest(
            r#"
import { tool } from "perry/tools";
function key() { return "k"; }
class C { [key()]() {} @tool({}) run() {} }
const D = class { [key()]() {} @tool({}) run() {} };
"#,
        );
        let ids: Vec<_> = entries.iter().map(|e| e["id"].clone()).collect();
        assert_eq!(ids, [json!("C.run"), json!("D.run")]);
    }

    #[test]
    fn a_parameter_named_param_does_not_keep_the_annotation_alive() {
        let module = lower_src(
            r#"
import { tool, param } from "perry/tools";
class C { @tool({}) run(@param({ title: "V" }) param: string) {} }
"#,
        );
        assert_eq!(module.tools[0].to_json()["parameters"][0]["title"], "V");
        let run = &module.classes[0].methods[0];
        assert!(run.params.iter().all(|p| p.decorators.is_empty()));
    }

    #[test]
    fn namespace_and_later_imports_and_negative_numbers_are_recognized() {
        let module = lower_src(
            r#"
class C {
  @tools.tool({ apple: { priority: -1 } })
  run(@tools.param({ title: "X" }) x: string) {}
  @tool({}) other() {}
}
import * as tools from "perry/tools";
import { tool } from "perry/tools";
"#,
        );
        let entries: Vec<_> = module.tools.iter().map(|t| t.to_json()).collect();
        assert_eq!(entries[0]["apple"]["priority"], json!(-1.0));
        assert_eq!(entries[0]["parameters"][0]["title"], "X");
        assert_eq!(entries[1]["id"], "C.other");
        assert!(
            module.classes[0]
                .methods
                .iter()
                .all(|m| m.decorators.is_empty())
        );
    }

    #[test]
    fn a_nullable_parameter_is_marked_for_the_mcp_schema() {
        let module = lower_src(
            r#"
import { tool } from "perry/tools";
class C { @tool({}) run(a: string | null, b: string) {} }
"#,
        );
        let params = &module.tools[0].parameters;
        assert_eq!((params[0].ty, params[0].nullable), ("string", true));
        assert_eq!((params[1].ty, params[1].nullable), ("string", false));
    }

    #[test]
    fn a_result_that_admits_null_or_undefined_is_nullable() {
        let module = lower_src(
            r#"
import { tool } from "perry/tools";
class C {
  @tool({}) a(): string | null { return null; }
  @tool({}) async b(): Promise<number | undefined> { return undefined; }
  @tool({}) c(): string { return ""; }
}
"#,
        );
        let results: Vec<_> = module
            .tools
            .iter()
            .map(|t| (t.result, t.result_nullable))
            .collect();
        assert_eq!(
            results,
            [("string", true), ("number", true), ("string", false)]
        );
    }

    #[test]
    fn each_tool_registers_right_after_its_class() {
        let module = lower_src(
            r#"
import { tool } from "perry/tools";
const before = 1;
class C { @tool({}) run(a: string, b: number) {} @tool({}) static make() {} }
class Ü { @tool({}) static go() {} }
const after = 2;
"#,
        );
        let calls: Vec<String> = module
            .init
            .iter()
            .filter_map(|stmt| match stmt {
                crate::ir::Stmt::Expr(crate::ir::Expr::Call { callee, args, .. })
                    if matches!(callee.as_ref(), crate::ir::Expr::ExternFuncRef { name, .. }
                        if name == "js_perry_tool_register") =>
                {
                    Some(format!("{args:?}"))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            calls,
            [
                r#"[String("C.run"), ClassRef("C"), String("run"), String("a,b"), Bool(false), String("{\"inputSchema\":{\"properties\":{\"a\":{\"type\":\"string\"},\"b\":{\"type\":\"number\"}},\"required\":[\"a\",\"b\"],\"type\":\"object\"},\"name\":\"C-run\"}")]"#,
                r#"[String("C.make"), ClassRef("C"), String("make"), String(""), Bool(true), String("{\"inputSchema\":{\"properties\":{},\"required\":[],\"type\":\"object\"},\"name\":\"C-make\"}")]"#,
                r#"[String("Ü.go"), ClassRef("Ü"), String("go"), String(""), Bool(true), String("")]"#,
            ]
        );
        let err = lowering_error(
            r#"
import { tool } from "perry/tools";
function f() { class C { @tool({}) run() {} } return C; }
"#,
        );
        assert!(err.contains("must be declared at module level"), "{err}");
    }
}
