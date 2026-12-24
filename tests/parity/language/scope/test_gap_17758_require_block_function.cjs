// A function declared in a block beside a `require` binding of the same name (#17758):
// a `const` or `let` binding keeps its value, a `var` takes the function when
// the block runs (ECMA-262 B.3.2), and a repeated `var` keeps the value.
const show = (n, f) => { try { console.log(n, String(f())); } catch (e) { console.log(n, e.name + ": " + e.message); } };
const util = require("util"), path = require("node:path"), os = require("os");
const { join, sep: SEP } = require("path"), { format } = require("util");
const events = require("events"), url = require("url"), fs = require("fs"), assert = require("assert"), qs = require("querystring"), crypto = require("crypto"), zlib = require("zlib");
{ function util() { return "block util"; } show("in block", () => util()); }
show("util", () => util.inspect(1)); show("util type", () => typeof util);
if (true) { function path() { return "p"; } show("in if", () => path()); }
show("path", () => path.join("a", "b")); show("path value", () => typeof path + typeof path.posix);
{ function join() { return "j"; } show("in block join", () => join("x", "y")); }
show("join", () => join("x", "y"));
{ async function format() {} show("async", () => typeof format()); }
show("format", () => format("%s", 1));
{ function* events() { yield 1; } show("gen", () => [...events()]); }
show("events", () => typeof new events().on + typeof events.EventEmitter);
switch (1) { case 1: function url() { return "u"; } show("in switch", () => url()); }
show("url", () => typeof url.fileURLToPath);
for (const i of [1]) { function fs() { return i; } show("in loop", () => fs()); }
show("fs", () => fs.existsSync("/"));
try { function assert() { return "t"; } show("in try", () => assert()); } catch {}
show("assert", () => typeof assert.equal);
{ { function qs() { return "deep"; } show("in nested", () => qs()); } show("between", () => qs.stringify({ a: 1 })); }
show("qs", () => qs.stringify({ a: 1 }));
{ let zlib = () => "let"; show("let", () => zlib()); } show("zlib", () => typeof zlib.gzipSync);
{ class crypto { static x() { return "class"; } } show("class", () => crypto.x()); } show("crypto", () => typeof crypto.createHash);
function inner() { { function os() { return "inner"; } show("fn block", () => os()); } return typeof os; }
show("inner", inner); show("os", () => typeof os.cpus);
function strict() { "use strict"; { function util() { return "s"; } show("strict block", () => util()); } return util.inspect(2); }
show("strict", strict);
const arrow = () => { "use strict"; { function path() { return "s"; } show("arrow block", () => path()); } return path.join("q", "r"); };
show("arrow", arrow);
show("later closure", (() => () => util.inspect(3))());
function plain() { return "outer"; }
function g() { "use strict"; { function plain() { return "block"; } show("plain block", () => plain()); } return plain(); }
show("outer function", g); show("outer function after", () => plain());
const loc = { f: 1 }; { function loc() { return "l"; } } show("local const", () => loc.f);
let mod = require("util"); { function mod() {} } show("let require", () => typeof mod.inspect);
var v = require("util"); { function v() { return "v"; } } show("var require", () => typeof v);
var twice = require("util"); if (typeof twice === "undefined") { var twice = 5; } show("second var", () => typeof twice.inspect);
var before = require("os"); show("before the block", () => typeof before.cpus); { function before() {} } show("after the block", () => typeof before);
var both = require("path"); function both() {} show("function and var", () => typeof both.join);
const own = require("os"); class Reader { read() { return typeof own.cpus; } } { function own() {} } show("class", () => new Reader().read());
const dep = require("./fixtures/block_function_dep.cjs"); { function dep() {} } show("user module", () => dep.x + require("./fixtures/block_function_dep.cjs").x);
