//! `@tool` / `@param` from `perry/tools`: compile-time annotations read into
//! `ToolDecl`s. They never run, so `lower_decorators` drops them.

use anyhow::{anyhow, bail, Result};
use serde_json::{Map, Value};
use swc_ecma_ast as ast;

use super::LoweringContext;
use crate::ir::{tool_json_type, ToolDecl, ToolParam};
use crate::lower_types::{extract_param_type_with_ctx, extract_ts_type_with_ctx};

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
    let ast::Expr::Ident(ident) = callee else {
        return None;
    };
    let local = ident.sym.as_ref();
    match ctx.lookup_native_module(local)? {
        (TOOLS_MODULE, method) => Some(method.unwrap_or(local)),
        _ => None,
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
    match call
        .args
        .first()
        .map(|arg| (arg.spread, literal_json(&arg.expr)))
    {
        None => Ok(Map::new()),
        Some((None, Some(Value::Object(config)))) => Ok(config),
        _ => bail!("{what}: the argument must be an object literal of literal values"),
    }
}

fn literal_json(expr: &ast::Expr) -> Option<Value> {
    Some(match expr {
        ast::Expr::Paren(p) => return literal_json(&p.expr),
        ast::Expr::Lit(ast::Lit::Str(s)) => s.value.as_str()?.into(),
        ast::Expr::Lit(ast::Lit::Num(n)) => serde_json::Number::from_f64(n.value)?.into(),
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
    let class = ctx
        .current_class
        .clone()
        .ok_or_else(|| anyhow!("`@tool` on `{name}` outside a class"))?;
    let what = format!("`@tool` on `{class}.{name}`");
    let config = annotation_config(dec, &what)?;

    let mut parameters = Vec::new();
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
        parameters.push(ToolParam {
            name: ident.id.sym.to_string(),
            ty: tool_json_type(&extract_param_type_with_ctx(&param.pat, Some(ctx))),
            required: required && !ident.id.optional && !has_default,
            config: param_config,
        });
    }
    let result = match &method.function.return_type {
        Some(ann) => tool_json_type(&extract_ts_type_with_ctx(&ann.type_ann, Some(ctx))),
        None => "any",
    };
    ctx.tools.push(ToolDecl {
        class,
        method: name.to_string(),
        config,
        parameters,
        result,
    });
    Ok(())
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
}
