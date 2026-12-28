//! WebAssembly code generation backend for Perry
//!
//! Compiles HIR modules to WebAssembly binary format for `--target wasm`.
//! Produces a self-contained HTML file with embedded WASM (base64) and JS runtime bridge.
//!
//! All JSValues use NaN-boxing (f64) consistent with perry-runtime.
//! Runtime operations (strings, console, objects) are imported from JavaScript.

#![forbid(unsafe_code)]

pub mod emit;
mod minify;

use anyhow::Result;
use perry_codec::base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use perry_hir::ir::Module;

/// DOM widgets shared with the web-runtime loader, without legacy value or state handling.
pub const UI_DOM_JS: &str = include_str!("../../perry/src/commands/compile/run_pipeline/ui_dom.js");

// Keep the legacy script's initialization order and bytes, including before minification.
static WASM_RUNTIME_JS: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    const MARKER: &str = "// @dom ";
    let mut sections = UI_DOM_JS.split(MARKER).skip(1);
    let mut runtime = include_str!("wasm_runtime.js").split(MARKER);
    let mut js = runtime.next().unwrap().to_owned();
    for slot in runtime {
        let (name, rest) = slot.split_once('\n').unwrap();
        let section = sections.next().expect("missing ui_dom.js section");
        let (key, body) = section.split_once('\n').unwrap();
        assert_eq!(name, key, "mismatched ui_dom.js section");
        js.push_str(body);
        js.push_str(rest);
    }
    assert!(sections.next().is_none(), "unused ui_dom.js section");
    js
});

/// Compile multiple HIR modules into a self-contained HTML file with embedded WASM.
pub fn compile_modules_to_wasm_html(
    modules: &[(String, Module)],
    title: &str,
    minify: bool,
) -> Result<String> {
    let output = emit::compile_to_wasm_with_async(modules);
    let wasm_b64 = BASE64.encode(&output.wasm_bytes);

    let runtime_js = if minify {
        minify::minify_js(&WASM_RUNTIME_JS)
    } else {
        WASM_RUNTIME_JS.to_string()
    };

    // If there are async functions, inject them into the runtime
    let async_inject = if output.async_js.is_empty() {
        String::new()
    } else {
        format!(
            "\n// === Generated async function implementations ===\nconst __asyncFuncImpls = {{\n{}\n}};\n",
            output.async_js
        )
    };

    // If there are FFI imports, generate a comment listing them for the host to provide
    let ffi_comment = if output.ffi_imports.is_empty() {
        String::new()
    } else {
        format!(
            "\n// === FFI imports required (provide via __ffiImports or bootPerryWasm 2nd arg) ===\n// {}\n",
            output.ffi_imports.join(", ")
        )
    };

    let html = format!(
        r#"<!DOCTYPE html>
<html>
<head>
  <meta charset="UTF-8">
  <meta name="viewport" content="width=device-width, initial-scale=1.0">
  <title>{title}</title>
  <style>
    * {{ margin: 0; padding: 0; box-sizing: border-box; }}
    html, body {{ width: 100vw; height: 100vh; overflow: hidden; }}
    #perry-root {{ width: 100%; flex: 1 1 0%; min-height: 0; display: flex; flex-direction: column; overflow: hidden; }}
  </style>
</head>
<body>
  <div id="perry-root"></div>
  <script>
{runtime_js}{async_inject}{ffi_comment}
  </script>
  <script>
window.__perryWasmB64 = "{wasm_b64}";
bootPerryWasm("{wasm_b64}").catch(e => {{
  document.getElementById("perry-root").textContent = "WASM Error: " + e.message;
  console.error("Boot error:", e);
}});
  </script>
</body>
</html>"#,
        title = html_escape(title),
        runtime_js = runtime_js,
        async_inject = async_inject,
        ffi_comment = ffi_comment,
        wasm_b64 = wasm_b64,
    );

    Ok(html)
}

/// Get the list of FFI function names that a WASM module requires as imports.
pub fn get_ffi_imports(modules: &[(String, Module)]) -> Vec<String> {
    let output = emit::compile_to_wasm_with_async(modules);
    output.ffi_imports
}

/// Get the raw WASM binary (for non-HTML output)
pub fn compile_modules_to_wasm(modules: &[(String, Module)]) -> Result<Vec<u8>> {
    Ok(emit::compile_to_wasm(modules))
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::WASM_RUNTIME_JS;

    #[test]
    fn text_input_callbacks_pass_plain_js_strings_to_wasm_closures() {
        assert_eq!(
            WASM_RUNTIME_JS
                .matches("callWasmClosure(el._perryCallback, el.value)")
                .count(),
            4,
            "TextField, SecureField, TextArea, and DatePicker must pass their DOM strings directly"
        );
        assert!(
            !WASM_RUNTIME_JS
                .lines()
                .any(|line| { line.contains("callWasmClosure") && line.contains("fromJsValue") }),
            "callWasmClosure owns JS-value conversion; callers must not pre-box arguments"
        );
    }
}

#[cfg(test)]
mod max_width_tests {
    use super::*;
    use perry_hir::{Expr, Stmt};

    #[test]
    fn max_width_uses_the_runtime_bridge() {
        let mut module = Module::new("max_width");
        module.init.push(Stmt::Expr(Expr::NativeMethodCall {
            byte_offset: 0,
            module: "perry/ui".into(),
            class_name: None,
            object: None,
            method: "widgetSetMaxWidth".into(),
            args: vec![Expr::Number(1.0), Expr::Number(640.0)],
        }));
        let modules = vec![("max_width".into(), module)];
        let wasm = compile_modules_to_wasm(&modules).unwrap();
        // UI calls use the generic bridge with the mapped runtime name in the
        // data section (the separate FFI import list is for declare functions).
        let symbol = b"perry_ui_widget_set_max_width";
        assert!(wasm.windows(symbol.len()).any(|bytes| bytes == symbol));
    }
}

#[cfg(test)]
mod scoped_temp_tests;
