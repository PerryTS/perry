// Names in the body like those the compiler gives to its imports: `_req_N` for
// the N-th required module, `_lazyreq_N` when only functions require it. Each
// line uses one module and one form of the name.
const kind = (value) => typeof value;

console.log("var", kind(require("util")));
var _req_0 = "mine 0";
const _req_1 = 1;
console.log("const", kind(require("path")));
const r = require;
console.log("alias of require", kind(r("os")), kind(require("os")));
var _req_2 = "mine 2";
console.log("module.require", kind(module.require("url")), kind(require("url")));
var _req_3 = "mine 3";
console.log("function", kind(require("events").EventEmitter));
function _req_4() { return "mine 4"; }
_req_5 = "mine 5";
console.log("undeclared", kind(require("zlib")), _req_5);

const show = (name, f) => { console.log(name, f()); };
show("function expression", function _lazyreq_6() { return kind(_lazyreq_6) + " " + kind(require("querystring")); });
show("class expression", () => new (class _lazyreq_7 { a() { return kind(_lazyreq_7) + " " + kind(require("string_decoder")); } })().a());
show("var, in a function", () => kind(require("crypto")));
var _lazyreq_8 = "mine 8";
show("alias of require, in a function", () => kind(r("assert")) + " " + kind(require("assert")));
var _lazyreq_9 = "mine 9";
_lazyreq_10 = "mine 10";
show("undeclared, in a function", () => kind(require("tty")) + " " + _lazyreq_10);
console.log(_req_0, _req_1, _req_2, _req_3, _req_4(), _lazyreq_8, _lazyreq_9);

const { performance } = require("perf_hooks");
console.log("destructured", kind(performance));
var _req_11 = "mine 11";
