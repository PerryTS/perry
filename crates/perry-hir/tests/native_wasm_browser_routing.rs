#![cfg(feature = "native-frontend-host")]
use perry_hir::{Expr, Module, Stmt, lower_module_full};

fn lower(body: &str) -> Module {
    let source = format!("function go(first:any, second:any, third:any) {{ {body} }}");
    let ast = perry_parser::parse_typescript(&source, "wasm-browser.ts").unwrap();
    lower_module_full(
        &ast,
        "wasm_browser",
        "wasm-browser.ts",
        41,
        None,
        None,
        None,
        false,
        false,
    )
    .unwrap()
    .0
}
fn returned(module: &Module) -> &Expr {
    module
        .functions
        .iter()
        .find(|f| f.name == "go")
        .unwrap()
        .body
        .iter()
        .find_map(|s| {
            if let Stmt::Return(Some(value), _) = s {
                Some(value)
            } else {
                None
            }
        })
        .unwrap()
}
fn no_static(module: &Module) {
    let ir = format!("{module:?}");
    for name in [
        "WebAssemblyInstantiate",
        "WebAssemblyModuleNew",
        "WebAssemblyModuleExports",
        "WebAssemblyModuleImports",
        "WebAssemblyModuleCustomSections",
        "WebAssemblyCompile",
        "WebAssemblyValidate",
        "WebAssemblyCallExport",
    ] {
        assert!(!ir.contains(name), "static Wasm operation {name}: {ir}");
    }
}
#[test]
fn native_wasm_calls_keep_get_before_arguments_and_all_extra_spreads() {
    for namespace in [
        "WebAssembly",
        "globalThis.WebAssembly",
        "window.WebAssembly",
        "self.WebAssembly",
    ] {
        for method in [
            "instantiate",
            "compile",
            "validate",
            "instantiateStreaming",
            "compileStreaming",
            "Module.exports",
            "Module.imports",
            "Module.customSections",
        ] {
            let m = lower(&format!(
                "return {namespace}.{method}(first(), ...second(), third());"
            ));
            no_static(&m);
            let Expr::NativeMethodCall {
                module,
                object: Some(_),
                method,
                args,
                ..
            } = returned(&m)
            else {
                panic!("{:?}", returned(&m))
            };
            assert_eq!(module, "__perry_native_language");
            assert_eq!(method, "apply");
            let Expr::ArraySpread(values) = &args[1] else {
                panic!("missing ordered argument vector")
            };
            assert_eq!(values.len(), 3);
            assert!(matches!(values[1], perry_hir::ArrayElement::Spread(_)));
        }
    }
}
#[test]
fn native_wasm_all_resource_constructors_keep_real_callee_and_newtarget() {
    for namespace in ["WebAssembly", "globalThis.WebAssembly"] {
        for ctor in [
            "Module",
            "Instance",
            "Memory",
            "Table",
            "Global",
            "Tag",
            "Exception",
        ] {
            let m = lower(&format!(
                "return new {namespace}.{ctor}(first(), second(), third());"
            ));
            no_static(&m);
            let Expr::NewDynamic { args, .. } = returned(&m) else {
                panic!("{:?}", returned(&m))
            };
            assert_eq!(args.len(), 3);
        }
    }
}
#[test]
fn native_wasm_replacement_shadow_alias_and_borrowed_call_are_observable() {
    for body in [
        "globalThis.WebAssembly=first(); return WebAssembly.instantiate(second(), third());",
        "Object.defineProperty(globalThis,'WebAssembly',{get(){return first();}}); return WebAssembly.instantiate(second(),third());",
        "const WebAssembly=first(); return WebAssembly.instantiate(second(),third());",
        "const W=first.WebAssembly; return W.instantiate(second(),third());",
        "const f=first.WebAssembly.instantiate; return f.call(first.WebAssembly,second(),third());",
        "return new WebAssembly.Module(first());",
    ] {
        no_static(&lower(body));
    }
}
