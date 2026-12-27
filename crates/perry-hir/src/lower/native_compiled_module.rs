//! AST facts and compiler-private import.meta operation for admitted packages.
use crate::ir::{Expr, NativeModuleFacts};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

pub(crate) const PRIVATE_MODULE: &str = "__perry_compiled_module_private_v1";
#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct ParsedFacts {
    pub flags: u32,
    pub requests: u32,
    pub exports: u32,
    pub dynamic: u32,
    function_depth: u32,
}
impl Visit for ParsedFacts {
    fn visit_module_decl(&mut self, node: &ast::ModuleDecl) {
        // A sloppy CommonJS wrap keeps CommonJS identity and sloppy source
        // strictness (module_strict::module_has_module_goal): its synthetic
        // loader import is still a request, but not module syntax.
        let sloppy_cjs_loader = matches!(node, ast::ModuleDecl::Import(v)
            if super::module_strict::is_sloppy_commonjs_wrap_import(v));
        if !sloppy_cjs_loader {
            self.flags |= 1;
        }
        match node {
            ast::ModuleDecl::Import(v) => {
                if !v.type_only
                    && (v.specifiers.is_empty()
                        || v.specifiers.iter().any(
                            |s| !matches!(s, ast::ImportSpecifier::Named(n) if n.is_type_only),
                        ))
                {
                    self.requests = self.requests.saturating_add(1);
                }
            }
            ast::ModuleDecl::ExportNamed(v) if !v.type_only => {
                let names = v
                    .specifiers
                    .iter()
                    .filter(|s| !matches!(s, ast::ExportSpecifier::Named(n) if n.is_type_only))
                    .count() as u32;
                if v.src.is_some() && (v.specifiers.is_empty() || names != 0) {
                    self.requests = self.requests.saturating_add(1);
                }
                self.exports = self.exports.saturating_add(names);
            }
            ast::ModuleDecl::ExportAll(v) if !v.type_only => {
                self.requests = self.requests.saturating_add(1);
                // Export-star names require module linking. This sentinel is
                // deliberately inadmissible to the single-module host.
                self.exports = u32::MAX;
            }
            ast::ModuleDecl::ExportDefaultDecl(_) | ast::ModuleDecl::ExportDefaultExpr(_) => {
                self.exports = self.exports.saturating_add(1)
            }
            ast::ModuleDecl::ExportDecl(v) => {
                let names = match &v.decl {
                    ast::Decl::Fn(_) | ast::Decl::Class(_) => 1,
                    ast::Decl::Var(v) => v.decls.iter().map(|v| binding_count(&v.name)).sum(),
                    ast::Decl::Using(v) => v.decls.iter().map(|v| binding_count(&v.name)).sum(),
                    ast::Decl::TsEnum(_) | ast::Decl::TsModule(_) => 1,
                    _ => 0,
                };
                self.exports = self.exports.saturating_add(names);
            }
            ast::ModuleDecl::TsImportEquals(_)
            | ast::ModuleDecl::TsExportAssignment(_)
            | ast::ModuleDecl::TsNamespaceExport(_) => {
                // These need TS/host module-linking semantics not attested by
                // this single-package ABI. Never admit them as dependency-free.
                self.requests = u32::MAX;
            }
            _ => {}
        }
        node.visit_children_with(self);
    }
    fn visit_meta_prop_expr(&mut self, node: &ast::MetaPropExpr) {
        if matches!(node.kind, ast::MetaPropKind::ImportMeta) {
            self.flags |= 1;
        }
    }
    fn visit_call_expr(&mut self, node: &ast::CallExpr) {
        if matches!(node.callee, ast::Callee::Import(_)) {
            self.dynamic = self.dynamic.saturating_add(1);
        }
        node.visit_children_with(self);
    }
    fn visit_function(&mut self, node: &ast::Function) {
        self.function_depth += 1;
        node.visit_children_with(self);
        self.function_depth -= 1;
    }
    fn visit_arrow_expr(&mut self, node: &ast::ArrowExpr) {
        self.function_depth += 1;
        node.visit_children_with(self);
        self.function_depth -= 1;
    }
    fn visit_await_expr(&mut self, node: &ast::AwaitExpr) {
        if self.function_depth == 0 {
            self.flags |= 3;
        }
        node.visit_children_with(self);
    }
    fn visit_for_of_stmt(&mut self, node: &ast::ForOfStmt) {
        if node.is_await && self.function_depth == 0 {
            self.flags |= 3;
        }
        node.visit_children_with(self);
    }
    fn visit_using_decl(&mut self, node: &ast::UsingDecl) {
        if node.is_await && self.function_depth == 0 {
            self.flags |= 3;
        }
        node.visit_children_with(self);
    }
}

fn binding_count(pat: &ast::Pat) -> u32 {
    match pat {
        ast::Pat::Ident(_) => 1,
        ast::Pat::Array(v) => v.elems.iter().flatten().map(binding_count).sum(),
        ast::Pat::Object(v) => v
            .props
            .iter()
            .map(|p| match p {
                ast::ObjectPatProp::KeyValue(p) => binding_count(&p.value),
                ast::ObjectPatProp::Assign(_) => 1,
                ast::ObjectPatProp::Rest(p) => binding_count(&p.arg),
            })
            .sum(),
        ast::Pat::Assign(v) => binding_count(&v.left),
        ast::Pat::Rest(v) => binding_count(&v.arg),
        _ => 0,
    }
}
pub(crate) fn parse(module: &ast::Module, source_file_path: &str) -> NativeModuleFacts {
    let mut facts = ParsedFacts::default();
    module.visit_with(&mut facts);
    let original_syntax_flags = facts.flags;
    // Use the same explicit parser format policy as ordinary strictness.
    if perry_parser::file_is_es_module_by_format(source_file_path) {
        facts.flags |= 1;
    }
    NativeModuleFacts {
        original_syntax_flags,
        flags: facts.flags,
        requests: facts.requests,
        exports: facts.exports,
        dynamic: facts.dynamic,
    }
}
pub(crate) fn import_meta() -> Expr {
    Expr::NativeMethodCall {
        module: PRIVATE_MODULE.into(),
        class_name: None,
        object: None,
        method: "import_meta".into(),
        args: Vec::new(),
        // Compiler-private operation with no source construct of its own.
        byte_offset: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{Module, Stmt};
    fn lowered(source: &str, path: &str) -> Module {
        let ast = perry_parser::parse_typescript(source, path).unwrap();
        crate::lower_module_full(&ast, "facts", path, 41, None, None, None, false, false)
            .unwrap()
            .0
    }
    fn returned<'a>(module: &'a Module, name: &str) -> &'a Expr {
        module
            .functions
            .iter()
            .find(|function| function.name == name)
            .unwrap()
            .body
            .iter()
            .find_map(|stmt| match stmt {
                Stmt::Return(Some(value), _) => Some(value),
                _ => None,
            })
            .unwrap()
    }
    fn lexical_meta(value: &Expr) -> bool {
        matches!(value, Expr::NativeMethodCall { module, method, object: None, args, .. }
            if module == PRIVATE_MODULE && method == "import_meta" && args.is_empty())
    }
    fn facts(source: &str) -> NativeModuleFacts {
        let ast = perry_parser::parse_typescript(source, "facts.cts").unwrap();
        parse(&ast, "facts.cts")
    }
    #[test]
    fn native_facts_preserve_authored_syntax_and_erased_type_imports() {
        assert_eq!(
            facts("const text = 'import.meta await export'; // import('x')"),
            NativeModuleFacts::default()
        );
        assert_eq!(
            facts("export {};"),
            NativeModuleFacts {
                original_syntax_flags: 1,
                flags: 1,
                ..Default::default()
            }
        );
        assert_eq!(
            facts("import {type A} from 'types'; export type {A};").requests,
            0
        );
        assert_eq!(facts("export {} from './empty.js';").requests, 1);
        assert_eq!(facts("export * from './other.js';").exports, u32::MAX);
        let module = lowered(
            "export {}; if(false) import('./dead.js'); function later(){ return import('./later.js'); }",
            "facts.ts",
        );
        assert_eq!(module.native_module_facts.unwrap().dynamic, 2);
        assert_eq!(facts("async function f(){ await value; }").flags, 0);
        assert_eq!(facts("await value;").flags, 3);
        assert_eq!(facts("for await (const value of values) {}").flags, 3);
    }
    #[test]
    fn native_facts_empty_esm_and_parser_module_format_preserve_top_this() {
        for (source, path) in [
            (
                "export {}; globalThis.top = this; function ordinary(){return this;}",
                "facts.ts",
            ),
            (
                "globalThis.top = this; function ordinary(){return this;}",
                "facts.mjs",
            ),
        ] {
            let module = lowered(source, path);
            assert_ne!(module.native_module_facts.unwrap().flags & 1, 0);
            assert!(module.init_is_strict);
            assert!(matches!(returned(&module, "ordinary"), Expr::This));
            assert!(module.functions.iter().all(|function| function.is_strict));
            let init = format!("{:?}", module.init);
            assert!(init.contains("Undefined") && !init.contains("ModuleTopThis"));
        }
        let script = lowered("globalThis.top = this;", "facts.cjs");
        assert_eq!(script.native_module_facts.unwrap().flags, 0);
        assert!(format!("{:?}", script.init).contains("ModuleTopThis"));
    }
    #[test]
    fn native_facts_import_meta_uses_one_lexical_operation_for_all_reads() {
        let module = lowered(
            "function bare(){return import.meta;} function read(){return import.meta.url;} function index(key:any){return import.meta[key];} function load(){return import.meta.require(\"./actual.js\");}",
            "facts.ts",
        );
        assert!(lexical_meta(returned(&module, "bare")));
        for function in ["read", "index"] {
            assert!(
                matches!(returned(&module, function), Expr::IndexGet { object, .. } if lexical_meta(object))
            );
        }
        assert!(
            matches!(returned(&module, "load"), Expr::NativeMethodCall { module, method, object: Some(object), .. } if module == "__perry_native_language" && method == "call" && lexical_meta(object))
        );
        assert_eq!(module.native_module_facts.unwrap().flags, 1);
    }
    #[test]
    fn native_facts_all_fields_and_presence_are_stable_hash_inputs() {
        let mut module = Module::new("empty");
        let baseline = crate::stable_hash::hash_module(&module);
        module.native_module_facts = Some(NativeModuleFacts::default());
        let empty = crate::stable_hash::hash_module(&module);
        assert_ne!(baseline, empty);
        for facts in [
            NativeModuleFacts {
                original_syntax_flags: 1,
                ..Default::default()
            },
            NativeModuleFacts {
                flags: 1,
                ..Default::default()
            },
            NativeModuleFacts {
                requests: 1,
                ..Default::default()
            },
            NativeModuleFacts {
                exports: 1,
                ..Default::default()
            },
            NativeModuleFacts {
                dynamic: 1,
                ..Default::default()
            },
        ] {
            module.native_module_facts = Some(facts);
            assert_ne!(empty, crate::stable_hash::hash_module(&module));
        }
    }
    #[test]
    fn native_facts_dynamic_code_attempts_reach_the_runtime_realm() {
        for expression in [
            "eval('1 + 2')",
            "(0, eval)('1 + 2')",
            "Function('return this')()",
            "new Function('return 3')",
        ] {
            let module = lowered(
                &format!("function go(){{return {expression};}}"),
                "facts.ts",
            );
            assert_eq!(
                module.functions.len(),
                1,
                "synthesized an eval body for {expression}"
            );
            assert!(
                matches!(
                    returned(&module, "go"),
                    Expr::Call { .. } | Expr::NewDynamic { .. }
                ),
                "folded {expression}"
            );
        }
    }
}
