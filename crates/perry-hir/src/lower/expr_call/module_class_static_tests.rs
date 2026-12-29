//! Namespace calls must retain the exported value as their receiver.
use crate::Module;
use perry_diagnostics::SourceCache;

fn hir(src: &str) -> String {
    let mut cache = SourceCache::new();
    let parsed = perry_parser::parse_typescript_with_cache(src, "namespace_static.ts", &mut cache)
        .expect("parse");
    let module: Module =
        crate::lower_module(&parsed.module, "test", "namespace_static.ts").expect("lower");
    format!("{module:?}")
}

#[test]
fn node_namespace_statics_call_the_exported_value() {
    for (module, class, method) in [
        ("url", "URL", "canParse"),
        ("buffer", "Buffer", "compare"),
        ("buffer", "Buffer", "isEncoding"),
        ("crypto", "KeyObject", "from"),
        ("worker_threads", "Worker", "getMaxListeners"),
        ("child_process", "ChildProcess", "getMaxListeners"),
        ("http", "Server", "getMaxListeners"),
        ("https", "Server", "getMaxListeners"),
    ] {
        for prefix in ["", "node:"] {
            let src = format!("import * as ns from '{prefix}{module}'; ns.{class}.{method}(1);");
            let h = hir(&src);
            assert!(
                !h.contains(&format!("class_name: Some(\"{class}\")")),
                "receiver-less native class call: {src}: {h}"
            );
            assert!(
                h.contains(&format!("property: \"{class}\""))
                    && h.contains(&format!("property: \"{method}\"")),
                "call lost the actual exported receiver/member: {src}: {h}"
            );
        }
    }
}

#[test]
fn module_wide_native_entries_keep_inherited_static_dispatch() {
    for (module, class, method) in [
        ("events", "EventEmitter", "getMaxListeners"),
        ("events", "EventEmitterAsyncResource", "getMaxListeners"),
        ("cluster", "Worker", "getMaxListeners"),
        ("stream", "Readable", "from"),
        ("stream", "Stream", "getDefaultHighWaterMark"),
        ("module", "Module", "isBuiltin"),
    ] {
        for prefix in ["", "node:"] {
            let src = format!("import * as ns from '{prefix}{module}'; ns.{class}.{method}(1);");
            let h = hir(&src);
            assert!(h.contains("NativeMethodCall"), "{src}: {h}");
            assert!(
                h.contains(&format!("class_name: Some(\"{class}\")")),
                "{src}: {h}"
            );
            assert!(h.contains(&format!("method: \"{method}\"")), "{src}: {h}");
        }
    }
}

#[test]
fn namespace_static_read_getter_spread_and_computed_forms_keep_the_receiver() {
    for src in [
        "import * as ns from 'node:url'; const f = ns.URL.canParse; f('http://x');",
        "import * as ns from 'node:perf_hooks'; ns.PerformanceObserver.supportedEntryTypes.includes('mark');",
        "import * as ns from 'node:url'; ns.URL.canParse(...['http://x']);",
        "import * as ns from 'node:async_hooks'; ns.AsyncLocalStorage.bind(...[() => 1]);",
        "import * as ns from 'node:url'; ns['URL']['canParse']('http://x');",
        "import * as ns from './classes.ts'; ns.Counter.add(2);",
        "import * as ns from './classes.ts'; const f = ns.Counter.add; f(2);",
        "import * as ns from './classes.ts'; ns.Counter.factory(2);",
    ] {
        let h = hir(src);
        assert!(!h.contains("NativeMethodCall"), "{src}: {h}");
        assert!(!h.contains("StaticMethodCall"), "{src}: {h}");
        assert!(h.contains("PropertyGet"), "{src}: {h}");
        assert!(h.contains("Call"), "{src}: {h}");
    }
}

#[test]
fn native_ffi_statics_and_server_call_keep_their_dispatch() {
    let h = hir("import * as n from 'node:net'; n.SocketAddress.parse('127.0.0.1:80');");
    assert!(h.contains("class_name: Some(\"SocketAddress\")"), "{h}");
    for module in ["http", "https"] {
        let h = hir(&format!(
            "import * as ns from 'node:{module}'; ns.Server.call({{}}, () => {{}});"
        ));
        assert!(
            h.contains(&format!("js_{module}_server_construct_with_this")),
            "{h}"
        );
    }
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn unknown_namespace_export_keeps_the_unimplemented_api_gate() {
    let h = hir("import * as ns from 'node:async_hooks'; ns.MissingConstructor.method();");
    assert!(h.contains("not implemented in Perry"), "{h}");
}

#[test]
fn named_constructor_getter_result_is_a_value_receiver() {
    let h = hir(
        "import { PerformanceObserver as P } from 'node:perf_hooks'; P.supportedEntryTypes.includes('mark');",
    );
    assert!(!h.contains("not implemented in Perry"), "{h}");
    assert!(
        !h.contains("class_name: Some(\"supportedEntryTypes\")"),
        "{h}"
    );
    assert!(
        h.contains("supportedEntryTypes") && h.contains("includes"),
        "{h}"
    );
}

#[test]
fn named_native_function_members_are_value_receivers() {
    let h = hir("import { readFileSync as read } from 'node:fs'; read.extension.method();");
    assert!(!h.contains("not implemented in Perry"), "{h}");
    assert!(
        h.contains("PropertyGet") && h.contains("extension") && h.contains("method"),
        "{h}"
    );
}

#[test]
fn members_of_a_named_process_function_are_not_process_exports() {
    for prefix in ["", "node:"] {
        for receiver in ["f", "(f as any)", "f!"] {
            let h = hir(&format!(
                "import {{ hrtime as f }} from '{prefix}process'; {receiver}.bigint();"
            ));
            assert!(h.contains("ProcessHrtimeBigint"), "{receiver}: {h}");
            let h = hir(&format!(
                "import {{ memoryUsage as f }} from '{prefix}process'; {receiver}.rss();"
            ));
            assert!(
                h.contains("ProcessMemoryUsage") && h.contains("property: \"rss\""),
                "{receiver}: {h}"
            );
        }
    }
    // `process` that is a parameter, a local, a function or another import.
    for receiver in [
        "process.hrtime",
        "(process.hrtime as any)",
        "process.hrtime!",
        "(process.hrtime)",
    ] {
        let call = format!("{receiver}.bigint()");
        assert!(
            hir(&format!("{call};")).contains("ProcessHrtimeBigint"),
            "{call}"
        );
        for src in [
            format!("export function g(process: any) {{ return {call}; }}"),
            format!("export function g(f: any) {{ const process = f; return {call}; }}"),
            format!("function process() {{}} {call};"),
            format!("import process from './mine'; {call};"),
            format!("import * as process from './mine'; {call};"),
        ] {
            let h = hir(&src);
            assert!(!h.contains("ProcessHrtimeBigint"), "{src}: {h}");
        }
    }
    for src in [
        "import process from 'node:process'; process.hrtime.bigint();",
        "import * as process from 'process'; process.hrtime.bigint();",
    ] {
        let h = hir(src);
        assert!(h.contains("ProcessHrtimeBigint"), "{src}: {h}");
    }
    // Arguments are kept.
    for src in [
        "process.hrtime.bigint(globalThis.marker);",
        "process.memoryUsage.rss(globalThis.marker);",
    ] {
        let h = hir(src);
        assert!(h.contains("Sequence") && h.contains("marker"), "{src}: {h}");
    }
    // The members of another function, of a local, and of no function.
    for src in [
        "import { cwd } from 'node:process'; cwd.bigint();",
        "import { hrtime } from 'node:process'; export function g(hrtime: any) { hrtime.bigint(); }",
        "import { nextTick } from 'node:process'; nextTick.missing();",
    ] {
        let h = hir(src);
        assert!(!h.contains("ProcessHrtimeBigint"), "{src}: {h}");
        assert!(!h.contains("not implemented in Perry"), "{src}: {h}");
    }
}

#[test]
fn named_data_exports_dispatch_their_own_members() {
    for (module, export, method) in [
        ("worker_threads", "parentPort", "close"),
        ("worker_threads", "parentPort", "hasRef"),
        ("worker_threads", "parentPort", "listenerCount"),
        ("worker_threads", "parentPort", "unknownMethod"),
        ("http", "METHODS", "map"),
        ("http", "STATUS_CODES", "hasOwnProperty"),
    ] {
        for prefix in ["", "node:"] {
            for receiver in [
                export.to_string(),
                format!("({export} as any)"),
                format!("{export}!"),
            ] {
                let src = format!(
                    "import {{ {export} }} from '{prefix}{module}'; {receiver}.{method}();"
                );
                let h = hir(&src);
                assert!(!h.contains("not implemented in Perry"), "{src}: {h}");
                assert!(!h.contains(&format!("method: \"{method}\"")), "{src}: {h}");
                assert!(h.contains(&format!("property: \"{method}\"")), "{src}: {h}");
            }
        }
    }
}
