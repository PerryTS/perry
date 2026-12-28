// In a module eval is strict: its declarations stay inside, its assignments
// write the bindings it sees.
import { join } from "node:path";
function t() {}
class K {}
let l = 1; const c = 2; var v = 3;
const n = String(process.argv.length * 3);
function show(name, s) { let r; try { r = eval(s); } catch (e) { r = e.name + ": " + e.message; } console.log(name, r); }
console.log(eval("var t = " + n + "; t * 3"), typeof t);
console.log(eval("var K = " + n + "; K * 3"), typeof K);
console.log(eval("var l = " + n + "; l * 3"), l);
console.log(eval("var c = " + n + "; c * 3"), c);
console.log(eval("var v = " + n + "; v * 3"), v);
console.log(eval("var join = " + n + "; join * 3"), typeof join);
console.log(eval("t = " + n + "; t * 3"), typeof t);
show("K", "K = " + n + "; typeof K"); console.log(typeof K);
show("c", "c = " + n);
show("l", "l = " + n + "; l"); console.log(l);
show("v", "v = " + n + "; v"); console.log(v);
function outer() { function inner() {} const r = eval("var inner = " + n + "; inner * 3"); return [r, typeof inner]; }
console.log(outer());
function outer2() { function inner() {} const r = eval("inner = " + n + "; inner * 3"); return [r, typeof inner]; }
console.log(outer2());
class S { static m() { return eval("var S = " + n + "; S * 3"); } static q() { try { return eval("S = " + n); } catch (e) { return e.name + ": " + e.message; } } }
console.log(S.m(), S.q(), typeof S);
const fe = function me() { return eval("var me = " + n + "; me * 3"); }; console.log(fe());
console.log(eval("function show() { return " + n + "; } show()"), typeof show);
