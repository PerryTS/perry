use super::*;
use crate::capability::{CapabilityPolicy, audit_capabilities_of_uses};
use crate::egress::audit_egress_of_uses;
use crate::lockdown::audit_lockdown_of_uses;

const FILE: &str = "/repo/node_modules/dep/index.ts";

fn uses(source: &str) -> BTreeSet<StdlibUse> {
    let module = perry_parser::parse_typescript(source, "index.ts").unwrap();
    scan(&module, 0).uses
}

fn needs(source: &str) -> BTreeSet<&'static str> {
    let policy = CapabilityPolicy::from([("*".to_string(), Vec::new())]);
    let violations = audit_capabilities_of_uses(&uses(source), FILE, &policy, Some("app"));
    violations.iter().map(|v| v.required).collect()
}

fn refused_hosts(source: &str) -> usize {
    let allowed = ["good.example".to_string()];
    audit_egress_of_uses(&uses(source), FILE, &allowed, false).len()
}

#[test]
fn a_function_needs_its_permission_however_it_is_reached() {
    for source in [
        "import { rmSync } from 'fs'; rmSync('x');",
        "import { rmSync as r } from 'node:fs'; const q = r; q('x');",
        "import fs from 'fs'; fs.rmSync('x');",
        "import fs from 'fs'; fs['rm' + 'Sync']('x');",
        "import * as fs from 'fs'; fs.promises.rm('x');",
        "import { promises } from 'fs'; promises.rm('x');",
        "import { default as fs } from 'fs'; fs?.rmSync('x');",
        "import { rm } from 'fs/promises'; await rm('x');",
        "const { rmSync } = require('fs'); rmSync('x');",
        "require('fs').rmSync.call(null, 'x');",
        "Reflect.apply(require('fs').rmSync, null, ['x']);",
        "let fs; fs = require('fs'); fs.rmSync('x');",
        "const name = 'node:fs'; require(name).rmSync('x');",
        "const fs = __importStar(require('fs')); fs.rmSync('x');",
        "const fs = (0, _interopRequireDefault(require('fs'))); fs.default.rmSync('x');",
        "(await import('fs')).rmSync('x');",
        "const { default: { rmSync } } = await import('fs'); rmSync('x');",
        "process.getBuiltinModule('fs').rmSync('x');",
        "import { createRequire } from 'module'; createRequire(import.meta.url)('fs').rmSync('x');",
        "import m from 'module'; const load = m.createRequire('/x'); load('fs').rmSync('x');",
        "module.require('fs').rmSync('x');",
        "function f({ rmSync } = require('fs')) { rmSync('x'); }",
        "(function (fs) { fs.rmSync('x'); })(require('fs'));",
        "export { rmSync } from 'fs';",
        "import { rmSync } from 'fs'; export { rmSync };",
        "class A { rm = require('fs').rmSync; }",
        "new Function('require(\"fs\").rmSync(\"x\")')();",
        "(() => {}).constructor('require(\"fs\").rmSync(\"x\")')();",
        "[].constructor.constructor('require(\"fs\").rmSync(\"x\")')();",
        "[].constructor?.constructor('require(\"fs\").rmSync(\"x\")')();",
        "[]?.constructor.constructor('require(\"fs\").rmSync(\"x\")')();",
        "[].constructor.constructor?.('require(\"fs\").rmSync(\"x\")')();",
        "function f(g) { return new g.constructor('a', 'require(\"fs\").rmSync(\"x\")')(); }",
        "export const { rmSync } = require('fs');",
        "import fs from 'fs'; export const { rmSync: remove } = fs;",
        "import fs from 'fs'; export const { promises: { rm } } = fs;",
    ] {
        assert_eq!(needs(source), BTreeSet::from(["fs:write"]), "{source}");
    }
}

#[test]
fn a_module_that_goes_elsewhere_needs_all_of_it() {
    for source in [
        "import fs from 'fs'; use(fs);",
        "import fs from 'fs'; fs[name]('x');",
        "import fs from 'fs'; const { ...all } = fs;",
        "module.exports = require('fs');",
        "export * from 'fs';",
        "export const fs = require('fs');",
        "import fs from 'fs'; export const { promises } = fs;",
        "import fs from 'fs'; export default { fs };",
        "for (const m of [require('fs')]) m.rmSync('x');",
        "import('fs').then((fs) => fs.rmSync('x'));",
    ] {
        assert_eq!(
            needs(source),
            BTreeSet::from(["fs:read", "fs:write"]),
            "{source}"
        );
    }
}

/// The driver makes `import * as fs from 'fs'` and `export * from 'fs'` name the
/// module that it generates for the builtin.
#[test]
fn the_generated_module_of_a_builtin_counts_as_the_builtin() {
    let file = std::path::Path::new("/repo/.cache").join(generated_file("fs"));
    let file = file.to_str().unwrap().replace('\\', "/");
    let all = BTreeSet::from(["fs:read", "fs:write"]);
    for (source, expected) in [
        ("import * as fs from 'FILE'; use(fs);", all.clone()),
        ("export * from 'FILE';", all),
        (
            "import * as fs from 'FILE'; const { rmSync } = fs; rmSync('x');",
            BTreeSet::from(["fs:write"]),
        ),
        (
            "import * as fs from 'FILE'; fs.default.rmSync('x');",
            BTreeSet::from(["fs:write"]),
        ),
    ] {
        assert_eq!(needs(&source.replace("FILE", &file)), expected, "{source}");
    }
    let own = "export * from './fixtures/native-esm-6673.ts';";
    assert_eq!(needs(own), BTreeSet::new());
}

#[test]
fn what_is_known_only_at_run_time_needs_everything() {
    for source in [
        "require(name);",
        "import(name);",
        "const load = require; load(name);",
        "use(require);",
        "eval(text);",
        "new Function(text)();",
        "globalThis[name]('x');",
        "import vm from 'vm'; vm.runInThisContext('1');",
        "process.binding('fs');",
        "import { Worker } from 'worker_threads'; new Worker(text, { eval: true });",
        "require('node:not_a_module_yet').run();",
        "require.call(null, 'fs').rmSync('x');",
        "const { apply } = require; use(apply);",
        "export const { getBuiltinModule } = process;",
        "export const { createRequire } = require('module');",
        "use.constructor('return require(name)')();",
        "import { createRequire } from 'module'; createRequire.call(null, '/x')('fs').rmSync('x');",
    ] {
        assert_eq!(needs(source), BTreeSet::from(["*"]), "{source}");
    }
}

#[test]
fn each_kind_of_function_has_its_permission() {
    for (source, permission) in [
        ("import fs from 'fs'; fs.readFileSync('x');", "fs:read"),
        (
            "import cp from 'child_process'; cp.execSync('x');",
            "proc:exec",
        ),
        (
            "import cluster from 'cluster'; cluster.fork();",
            "proc:exec",
        ),
        ("Bun.spawn(['x']);", "proc:exec"),
        (
            "import http from 'http'; http.get('http://x.example/');",
            "net:connect",
        ),
        (
            "import http from 'http'; http.createServer();",
            "net:listen",
        ),
        ("import net from 'net'; new net.Socket();", "net:connect"),
        (
            "import tls from 'tls'; tls.connect(1, 'x.example');",
            "net:connect",
        ),
        (
            "import dns from 'dns'; dns.lookup('x.example', f);",
            "net:connect",
        ),
        ("new WebSocket('ws://x.example/');", "net:connect"),
        ("globalThis.fetch('http://x.example/');", "net:fetch"),
        ("const f = fetch; f('http://x.example/');", "net:fetch"),
        (
            "(function (g) { g.fetch('http://x.example/'); })(globalThis);",
            "net:fetch",
        ),
        (
            "Reflect.get(globalThis, 'fetch')('http://x.example/');",
            "net:fetch",
        ),
        (
            "Function('return this')().fetch('http://x.example/');",
            "net:fetch",
        ),
        ("fetch.call(null, 'http://x.example/');", "net:fetch"),
        ("const { env } = process; env.HOME;", "proc:env"),
        ("import { env } from 'process'; env.HOME;", "proc:env"),
        (
            "import { randomBytes } from 'crypto'; randomBytes(1);",
            "crypto",
        ),
    ] {
        assert_eq!(needs(source), BTreeSet::from([permission]), "{source}");
    }
}

#[test]
fn harmless_code_needs_nothing() {
    for source in [
        "import path from 'path'; use(path);",
        "import type { Stats } from 'fs'; let s: Stats;",
        "import type fs from 'fs'; let s: typeof fs;",
        "import fs from 'fs';",
        "typeof fetch === 'function'; typeof process !== 'undefined' && process.platform;",
        "const key = Symbol.for('x'); globalThis[key] = 1; globalThis[key]; globalThis[Symbol.for('y')];",
        "typeof globalThis[name]; globalThis[name] = 1;",
        "function fetch() {} fetch('x'); const process = { env: 1 }; process.env;",
        "const store = { rmSync() {} }; store.rmSync('x');",
        "Function('return this')().Math;",
        "import { STATUS_CODES } from 'http'; STATUS_CODES[200];",
        "require('./own'); require.resolve('x'); require.cache[name]; const { main } = require;",
        "socket.readyState === WebSocket.OPEN; fetch.name;",
        "import assert from 'assert'; assert(true);",
        "import EventEmitter from 'events'; new EventEmitter();",
        "class A { copy() { return new this.constructor('some text', 1); } }",
        "function f(g, text) { return new g.constructor(text); }",
    ] {
        assert_eq!(needs(source), BTreeSet::new(), "{source}");
    }
}

#[test]
fn every_module_of_the_table_has_a_rule() {
    // These run code or reach the system in ways no permission names.
    let everything = [
        "__disposable__",
        "__websocket__",
        "bun",
        "bun:ffi",
        "bun:jsc",
        "ffi",
        "inspector",
        "inspector/promises",
        "module",
        "repl",
        "vm",
        "wasi",
    ];
    let node = crate::ir::NODE_BUILTIN_MODULES;
    for module in crate::ir::NATIVE_MODULES.iter().chain(node) {
        let policy = CapabilityPolicy::from([("*".to_string(), Vec::new())]);
        let whole = BTreeSet::from([StdlibUse {
            module: module.to_string(),
            member: WHOLE.to_string(),
            target: None,
        }]);
        let violations = audit_capabilities_of_uses(&whole, FILE, &policy, None);
        let all = violations.iter().any(|v| v.required == "*");
        let expected = everything.contains(module) || module.starts_with("perry");
        let expected = expected
            && !matches!(
                *module,
                "perry/gc" | "perry/i18n" | "perry/thread" | "perry/yoga"
            );
        assert_eq!(all, expected, "{module}");
    }
}

#[test]
fn a_connection_needs_an_allowed_host() {
    for source in [
        "const r = await fetch('https://bad.example/');",
        "const f = () => fetch('https://bad.example/');",
        "fetch(url);",
        "fetch('https://bad.example\\\\@good.example/');",
        "import http from 'http'; http.get('http://bad.example/');",
        "import http from 'http'; http.get('http://good.example/', { host: 'bad.example' });",
        "import http from 'http'; http.request({ hostname: 'bad.example' });",
        "import http from 'http'; http.request(options);",
        "import http2 from 'http2'; http2.connect('https://bad.example');",
        "import net from 'net'; net.connect(80, 'bad.example');",
        "import net from 'net'; net.connect({ port: 80, host: 'bad.example' });",
        "import net from 'net'; new net.Socket().connect(80, 'bad.example');",
        "new WebSocket('wss://bad.example/');",
        "use(fetch);",
        "[url].map(fetch);",
        "fetch.call(null, 'https://bad.example/');",
        "fetch?.apply(null, ['https://bad.example/']);",
        "fetch.bind(null)('https://bad.example/');",
        "fetch[name](null, 'https://bad.example/');",
        "const { call } = fetch; use(call);",
        "use(Reflect.get(fetch, 'call'));",
        "import http from 'http'; http.get.call(null, 'http://bad.example/');",
        "import net from 'net'; new net.Socket.prototype.constructor();",
        "export const get = fetch;",
    ] {
        assert_eq!(refused_hosts(source), 1, "{source}");
    }
    for source in [
        "await fetch('https://good.example/x');",
        "fetch(new URL('https://good.example/x'));",
        "const base = 'https://good.example'; fetch(base + '/x', { method: 'POST' });",
        "import http from 'http'; http.get('http://good.example/', (r) => r);",
        "import http from 'http'; http.get('http://good.example/', { headers: {} }, f);",
        "import net from 'net'; net.connect(80, 'good.example');",
        "import net from 'net'; net.connect({ port: 80 });",
        "new WebSocket('wss://good.example/');",
        "typeof fetch;",
    ] {
        assert_eq!(refused_hosts(source), 0, "{source}");
    }
}

#[test]
fn lockdown_finds_what_starts_programs() {
    let count = |source: &str| audit_lockdown_of_uses(&uses(source), FILE).len();
    assert_eq!(
        count("const { execSync } = require('child_process'); execSync('x');"),
        1
    );
    assert_eq!(
        count("const run = require('child_process').execSync; run('x');"),
        1
    );
    assert_eq!(count("import cp from 'child_process'; use(cp);"), 1);
    assert_eq!(count("Bun.$`x`;"), 1);
    assert_eq!(count("import fs from 'fs'; fs.readFileSync('x');"), 0);
}

#[test]
fn a_module_in_a_data_address_is_a_text() {
    for source in [
        "import('data:text/javascript,export default 1');",
        "const at = 'data:text/javascript,1'; import(at);",
        "import(' DATA:text/javascript,1');",
    ] {
        assert_eq!(needs(source), BTreeSet::from(["*"]), "{source}");
    }
}

#[test]
fn only_a_constant_text_that_needs_no_permission_is_free() {
    let free = |source: &str| {
        let module = perry_parser::parse_typescript(source, "index.ts").unwrap();
        scan(&module, 0).free_texts.into_iter().collect::<Vec<_>>()
    };
    let function = "(function(a){\nreturn a\n})";
    for source in [
        "const F = Function; new F('a', 'return a');",
        "(() => {}).constructor('a', 'return a');",
        "function f(g) { return new g.constructor('a', 'return a'); }",
        "const F = Function; new F('a', 'return a'); F(process.argv[2]);",
    ] {
        assert_eq!(free(source), [function], "{source}");
    }
    assert_eq!(free("(0, eval)('1 + 1')"), ["1 + 1"]);
    for source in [
        "const F = Function; new F('return process.env')",
        "const F = Function; new F('return require(\"fs\")')",
        "const F = Function; new F('s', 'return eval(s)')",
        "const F = Function; new F(process.argv[2])",
    ] {
        assert_eq!(free(source), [""; 0], "{source}");
    }
    // A text inside a text counts for both.
    let nested = "const F = Function; new F('return Function(\"return process.env\")()')";
    assert_eq!(free(nested), [""; 0]);
}
