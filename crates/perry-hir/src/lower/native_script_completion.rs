//! Scope-preserving Script completion tracking. Private HIR locals are never
//! resolved through author bindings/with environments or reflected as globals.
use anyhow::{Result, bail};
use std::collections::HashSet;
use swc_common::DUMMY_SP;
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

pub(super) struct TrackedScript {
    pub module: ast::Module,
    pub completion: String,
    pub locals: Vec<String>,
}
#[derive(Default)]
struct Names(HashSet<String>);
impl Visit for Names {
    fn visit_ident(&mut self, ident: &ast::Ident) {
        self.0.insert(ident.sym.to_string());
    }
}
struct Tracker {
    used: HashSet<String>,
    locals: Vec<String>,
    completion: String,
}
impl Tracker {
    fn fresh(&mut self) -> String {
        let mut ordinal = self.locals.len();
        loop {
            let name = format!("__perry_native_completion_{ordinal}");
            ordinal += 1;
            if self.used.insert(name.clone()) {
                self.locals.push(name.clone());
                return name;
            }
        }
    }
    fn read(name: &str) -> Box<ast::Expr> {
        Box::new(ast::Expr::Ident(ast::Ident::new_no_ctxt(
            name.into(),
            DUMMY_SP,
        )))
    }
    fn undefined() -> Box<ast::Expr> {
        Box::new(ast::Expr::Unary(ast::UnaryExpr {
            span: DUMMY_SP,
            op: ast::UnaryOp::Void,
            arg: Box::new(ast::Expr::Lit(ast::Lit::Num(ast::Number {
                span: DUMMY_SP,
                value: 0.0,
                raw: None,
            }))),
        }))
    }
    fn assign(name: &str, value: Box<ast::Expr>) -> ast::Stmt {
        ast::Stmt::Expr(ast::ExprStmt {
            span: DUMMY_SP,
            expr: Box::new(ast::Expr::Assign(ast::AssignExpr {
                span: DUMMY_SP,
                op: ast::AssignOp::Assign,
                left: ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(
                    ast::BindingIdent {
                        id: ast::Ident::new_no_ctxt(name.into(), DUMMY_SP),
                        type_ann: None,
                    },
                )),
                right: value,
            })),
        })
    }
    fn reset(&self) -> ast::Stmt {
        Self::assign(&self.completion, Self::undefined())
    }
    fn single(&mut self, statement: &mut ast::Stmt) {
        let old = std::mem::replace(
            statement,
            ast::Stmt::Empty(ast::EmptyStmt { span: DUMMY_SP }),
        );
        let mut statements = vec![old];
        self.list(&mut statements);
        *statement = if statements.len() == 1 {
            statements.pop().unwrap()
        } else {
            ast::Stmt::Block(ast::BlockStmt {
                span: DUMMY_SP,
                ctxt: Default::default(),
                stmts: statements,
            })
        };
    }
    // Keep every label immediately attached to its iteration statement. A
    // block inserted between them would make `continue label` invalid.
    fn labeled_iteration(&mut self, statement: &mut ast::Stmt) -> bool {
        match statement {
            ast::Stmt::Labeled(label) => self.labeled_iteration(&mut label.body),
            ast::Stmt::While(loop_) => {
                self.single(&mut loop_.body);
                true
            }
            ast::Stmt::DoWhile(loop_) => {
                self.single(&mut loop_.body);
                true
            }
            ast::Stmt::For(loop_) => {
                self.single(&mut loop_.body);
                true
            }
            ast::Stmt::ForIn(loop_) => {
                self.single(&mut loop_.body);
                true
            }
            ast::Stmt::ForOf(loop_) => {
                self.single(&mut loop_.body);
                true
            }
            _ => false,
        }
    }
    fn list(&mut self, statements: &mut Vec<ast::Stmt>) {
        let mut tracked = Vec::new();
        for mut statement in std::mem::take(statements) {
            if matches!(statement, ast::Stmt::Labeled(_)) && self.labeled_iteration(&mut statement)
            {
                tracked.push(self.reset());
                tracked.push(statement);
                continue;
            }
            // These statements perform UpdateEmpty(..., undefined), including
            // the zero-iteration/unselected-arm cases. Blocks/declarations do not.
            if matches!(
                statement,
                ast::Stmt::If(_)
                    | ast::Stmt::While(_)
                    | ast::Stmt::DoWhile(_)
                    | ast::Stmt::For(_)
                    | ast::Stmt::ForIn(_)
                    | ast::Stmt::ForOf(_)
                    | ast::Stmt::Switch(_)
                    | ast::Stmt::Try(_)
                    | ast::Stmt::With(_)
            ) {
                tracked.push(self.reset());
            }
            match &mut statement {
                ast::Stmt::Expr(expression) => {
                    let value = std::mem::replace(&mut expression.expr, Self::undefined());
                    statement = Self::assign(&self.completion, value);
                }
                ast::Stmt::Block(block) => self.list(&mut block.stmts),
                ast::Stmt::If(branch) => {
                    self.single(&mut branch.cons);
                    if let Some(other) = &mut branch.alt {
                        self.single(other);
                    }
                }
                ast::Stmt::While(loop_) => self.single(&mut loop_.body),
                ast::Stmt::DoWhile(loop_) => self.single(&mut loop_.body),
                ast::Stmt::For(loop_) => self.single(&mut loop_.body),
                ast::Stmt::ForIn(loop_) => self.single(&mut loop_.body),
                ast::Stmt::ForOf(loop_) => self.single(&mut loop_.body),
                ast::Stmt::Labeled(label) => self.single(&mut label.body),
                ast::Stmt::With(with_) => self.single(&mut with_.body),
                ast::Stmt::Switch(switch) => {
                    for case in &mut switch.cases {
                        self.list(&mut case.cons);
                    }
                }
                ast::Stmt::Try(try_) => {
                    self.list(&mut try_.block.stmts);
                    if let Some(catch) = &mut try_.handler {
                        self.list(&mut catch.body.stmts);
                        catch.body.stmts.insert(0, self.reset());
                    }
                    if let Some(finally) = &mut try_.finalizer {
                        // A normal finally preserves the try/catch completion.
                        // An abrupt finally skips restoration and supplies its
                        // own tracked value to an enclosing break/continue.
                        let saved = self.fresh();
                        self.list(&mut finally.stmts);
                        finally.stmts.insert(0, self.reset());
                        finally
                            .stmts
                            .insert(0, Self::assign(&saved, Self::read(&self.completion)));
                        finally
                            .stmts
                            .push(Self::assign(&self.completion, Self::read(&saved)));
                    }
                }
                _ => {} // Never descend into a function/class declaration body.
            }
            tracked.push(statement);
        }
        *statements = tracked;
    }
}
pub(super) fn track(module: &ast::Module) -> Result<TrackedScript> {
    let mut names = Names::default();
    module.visit_with(&mut names);
    let mut tracker = Tracker {
        used: names.0,
        locals: vec![],
        completion: String::new(),
    };
    tracker.completion = tracker.fresh();
    let mut copy = module.clone();
    let mut statements = Vec::new();
    for item in std::mem::take(&mut copy.body) {
        match item {
            ast::ModuleItem::Stmt(statement) => statements.push(statement),
            _ => bail!("Browser Script contains module declaration"),
        }
    }
    tracker.list(&mut statements);
    copy.body = statements.into_iter().map(ast::ModuleItem::Stmt).collect();
    Ok(TrackedScript {
        module: copy,
        completion: tracker.completion,
        locals: tracker.locals,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BrowserCodeType, Expr, Module};
    fn lower(source: &str, path: &str, goal: BrowserCodeType) -> Result<Module> {
        let ast = perry_parser::parse_typescript(source, path)?;
        Ok(crate::lower_module_full(
            &ast,
            "browser",
            path,
            41,
            crate::LowerOptions {
                is_entry_module: true,
                browser_code_type: Some(goal),
                ..crate::LowerOptions::default()
            },
        )?
        .0)
    }
    #[test]
    fn browser_v2_explicit_goal_controls_pure_code_this_strictness_and_hash() {
        let source =
            "globalThis.top=this; globalThis.arrow=()=>this; function ordinary(){return this;}";
        let script = lower(source, "actual.mjs", BrowserCodeType::Script).unwrap();
        let module = lower(source, "actual.js", BrowserCodeType::Module).unwrap();
        assert!(!script.init_is_strict);
        assert!(module.init_is_strict);
        assert!(script.native_script_completion_local.is_some());
        assert!(module.native_script_completion_local.is_none());
        assert!(format!("{:?}", script.init).contains("value: This"));
        assert!(format!("{:?}", module.init).contains("Undefined"));
        assert!(script.functions.iter().all(|f| !f.is_strict));
        assert!(module.functions.iter().all(|f| f.is_strict));
        assert_ne!(
            crate::stable_hash::hash_module(&script),
            crate::stable_hash::hash_module(&module)
        );
        let strict=lower("'use strict'; globalThis.top=this; globalThis.arrow=()=>this; function ordinary(){return this;}","script.js",BrowserCodeType::Script).unwrap();
        assert!(strict.init_is_strict && strict.functions.iter().all(|f| f.is_strict));
        assert!(format!("{:?}", strict.init).contains("value: This"));
        assert!(!format!("{:?}", strict.init).contains("ModuleTopThis"));
    }
    #[test]
    fn browser_v2_script_rejects_conflicting_original_module_syntax() {
        for source in ["export {};", "import.meta;", "await 1;"] {
            assert!(
                lower(source, "script.js", BrowserCodeType::Script).is_err(),
                "accepted {source}"
            );
        }
        let module = lower(
            "if(false) import('./dead.js'); 5;",
            "script.js",
            BrowserCodeType::Script,
        )
        .unwrap();
        assert_eq!(module.native_module_facts.unwrap().dynamic, 1);
        assert_eq!(module.native_module_facts.unwrap().original_syntax_flags, 0);
    }
    #[test]
    fn browser_v2_private_completion_keeps_scope_names_and_with_bindings_private() {
        let module = lower(
            "var authored=1; with({'__perry_native_completion_0':99,undefined:17}){7;} (()=>{});",
            "script.js",
            BrowserCodeType::Script,
        )
        .unwrap();
        let completion = module.native_script_completion_local.unwrap();
        assert!(module.init.iter().any(
            |s| matches!(s,crate::Stmt::Return(Some(Expr::LocalGet(id)), _) if *id==completion)
        ));
        assert!(
            !module
                .annexb_global_undefined_names
                .iter()
                .any(|name| name.starts_with("__perry_native_completion_"))
        );
        assert!(
            !module
                .script_global_functions
                .iter()
                .any(|(name, _)| name.starts_with("__perry_native_completion_"))
        );
        assert!(
            !module
                .closure_display_names
                .values()
                .any(|name| name.starts_with("__perry_native_completion_"))
        );
        assert!(module.native_module_facts.is_some());
    }
    #[test]
    fn browser_v2_compound_completion_matches_javascript_updateempty_and_abrupt_finally() {
        let cases = [
            "1;var x;",
            "1;{}",
            "1;if(false)2;",
            "for(var i=0;i<3;i++){i;}",
            "1;while(false){2;}",
            "var i=0;while(i++<3){if(i===2)continue;i;}",
            "switch(2){case 1:1;break;case 2:7;default:9;}",
            "try{1;throw 0;}catch{}",
            "try{1;}finally{2;}",
            "outer:{try{1;}finally{2;break outer;}}",
            "for(var i=0;i<2;i++){try{i;}finally{if(i===0)continue;5;}}",
            "var __perry_native_completion_0=33;7;",
            "with({undefined:17}){9;}",
            "var i=0;outer:while(i++<3){if(i===2)continue outer;i;}",
            "outer:inner:for(var i=0;i<3;i++){i;if(i===1)continue outer;}",
            "var i=0;outer:do{i++;try{i;}finally{if(i<3)continue outer;}}while(i<3);",
            "outer:for(var k in {a:1,b:2}){k;continue outer;}",
        ];
        let fixtures: Vec<_> = cases
            .iter()
            .map(|source| {
                let ast = perry_parser::parse_typescript(source, "script.js").unwrap();
                let tracked = track(&ast).unwrap();
                let declarations = format!("let {};", tracked.locals.join(","));
                let code = format!(
                    "{}{};{}",
                    declarations,
                    swc_ecma_codegen::to_code(&tracked.module),
                    tracked.completion
                );
                (*source, code)
            })
            .collect();
        let json = serde_json::to_string(&fixtures).unwrap();
        let oracle = format!(
            "const vm=require('node:vm');for(const [original,tracked] of {json}){{function run(s){{try{{const value=vm.runInNewContext(s);return typeof value+':'+String(value)}}catch(e){{return 'throw:'+e.name+':'+e.message}}}}const a=run(original),b=run(tracked);if(a!==b)throw Error(original+' expected '+a+' got '+b);}} "
        );
        // The oracle is the pinned Node (`.node-version`). Without it the
        // comparison is skipped, except on CI, which must provide it.
        let pinned = format!("v{}", include_str!("../../../../.node-version").trim());
        let found = std::process::Command::new("node")
            .arg("--version")
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string());
        if found.as_deref() != Some(pinned.as_str()) {
            if std::env::var_os("CI").is_some() {
                panic!("pinned Node oracle {pinned} unavailable (found {found:?})");
            }
            eprintln!("SKIP: pinned Node oracle {pinned} unavailable (found {found:?})");
            return;
        }
        let result = std::process::Command::new("node")
            .args(["-e", &oracle])
            .output()
            .expect("Node completion oracle available");
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}
