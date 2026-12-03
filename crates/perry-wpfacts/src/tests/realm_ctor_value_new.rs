//! `new` of the realm's own global constructor as a value: node:util's
//! `TextEncoder` export is the global's value (perry-runtime
//! native_module/constants.rs `builtin_constructor_value`), and `new` of it
//! runs the intrinsic's [[Construct]] (class_registry/construct/builtin.rs
//! `web_text_construct`: `js_text_encoder_new`, as `new TextEncoder()`).
//! react-dom-server.node.development.js: `textEncoder = new util.TextEncoder()`.
use super::*;

fn first_tops(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    crate::topstop::take_captured()
}

#[test]
fn new_of_util_text_encoder_makes_no_top() {
    let blocks = first_tops(
        "const util = require(\"util\");\n\
         const e: any = new util.TextEncoder();\n\
         console.log(e.encode(\"abc\").length);\n",
    );
    assert!(blocks.is_empty(), "{}", blocks.join("\n"));
}

/// Every realm constructor reached as a value (aliased, through
/// `globalThis`, destructured from node:util) is constructed by the model
/// `new X()` by name runs: the value form makes a ⊤ exactly when the
/// by-name form does.
#[test]
fn new_of_a_realm_constructor_value_is_new_by_name() {
    for (name, args) in [
        ("TextEncoder", ""),
        ("TextDecoder", ""),
        ("URL", "\"http://a/\""),
        ("Map", ""),
    ] {
        let by_name = first_tops(&format!(
            "const v: any = new {name}({args});\nconsole.log(typeof v);\n"
        ));
        for form in [
            format!("const V: any = {name};\nconst v: any = new V({args});\nconsole.log(typeof v);\n"),
            format!("const V: any = (globalThis as any).{name};\nconst v: any = new V({args});\nconsole.log(typeof v);\n"),
        ] {
            let by_value = first_tops(&form);
            assert_eq!(
                by_value.is_empty(),
                by_name.is_empty(),
                "{name}: by value\n{}\nby name\n{}",
                by_value.join("\n"),
                by_name.join("\n")
            );
        }
    }
    let blocks = first_tops(
        "const { TextEncoder: TE } = require(\"util\");\n\
         console.log(new TE().encode(\"a\").length);\n",
    );
    assert!(blocks.is_empty(), "{}", blocks.join("\n"));
}

/// Rule D1 on a builtin namespace object: React's `disableLogs` /
/// `reenableLogs` (`Object.defineProperties(console, { log: props })`) write
/// `console.log` alone, with the descriptor's value: a later
/// `console.log(..)` calls the stored function or the intrinsic, no ⊤.
#[test]
fn define_on_console_writes_that_key_alone() {
    let blocks = first_tops(
        "let prevLog: any; let depth = 0;\n\
         function disabledLog() {}\n\
         function disableLogs() {\n\
           if (depth === 0) {\n\
             prevLog = console.log;\n\
             const props = { configurable: true, enumerable: true, value: disabledLog, writable: true };\n\
             Object.defineProperties(console, { log: props, info: props });\n\
           }\n\
           depth++;\n\
         }\n\
         function reenableLogs() {\n\
           depth--;\n\
           if (depth === 0) {\n\
             const props = { configurable: true, enumerable: true, writable: true };\n\
             Object.defineProperties(console, { log: Object.assign({}, props, { value: prevLog }) });\n\
           }\n\
         }\n\
         disableLogs(); reenableLogs();\n\
         console.log(\"x\"); console.info(\"y\"); console.warn(\"z\");\n",
    );
    assert!(blocks.is_empty(), "{}", blocks.join("\n"));
}

/// `Function.prototype.bind` / `call` / `apply` on a primitive `this` throw
/// a TypeError (ECMA-262 20.2.3.1-3; perry-runtime
/// `throw_fn_proto_not_callable`): a receiver that may be a function or a
/// number runs the function's `bind` and makes no ⊤ for the number.
#[test]
fn bind_on_a_maybe_number_receiver_makes_no_top() {
    let blocks = first_tops(
        "function f(this: any, a: any) { return a; }\n\
         const xs: any[] = [f, 5];\n\
         for (const x of xs) {\n\
           try { const g = x.bind(null, 1); console.log(g()); } catch (e) { console.log(\"t\"); }\n\
           try { console.log(x.call(null, 2), x.apply(null, [3]), x.toString(), Function.prototype[Symbol.hasInstance].call(x, {})); } catch (e) { console.log(\"u\"); }\n\
         }\n",
    );
    assert!(blocks.is_empty(), "{}", blocks.join("\n"));
}

/// thisNumberValue & co. on an Error, a Map or a Promise throw a TypeError
/// (ECMA-262 21.1.3; perry-runtime `number_receiver_or_throw`): a
/// `Number.prototype` method stored on an Error and run on it (as a
/// ToPrimitive `@@toPrimitive` would) makes no ⊤.
#[test]
fn number_method_on_an_error_makes_no_top() {
    let blocks = first_tops(
        "const e: any = new Error(\"x\");\n\
         e.f = Number.prototype.toExponential;\n\
         const m: any = new Map();\n\
         m.f = Boolean.prototype.valueOf;\n\
         try { console.log(e.f(), m.f()); } catch (x) { console.log(\"t\"); }\n",
    );
    assert!(blocks.is_empty(), "{}", blocks.join("\n"));
}
