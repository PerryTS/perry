// A member call on `undefined` / `null` throws the TypeError of the member read,
// before any argument runs.
const log = [];
const arg = x => { log.push(x); return x };
function P(n) { this.n = n }
P.prototype.go = function (x, y) { return "go" + this.n + x + y };
let lazy; const get = n => lazy || (lazy = new P(n));
const t = f => { try { return String(f()) } catch (e) { return e.constructor.name + ": " + e.message } };
function a(k) { let o; if (k) o = new P(1); return t(() => o.go(arg("a"), arg("b"))) }
function b(k) { const o = k ? new P(2) : null; return t(() => o.go(arg("c"), arg("d"))) }
let mod; const c = () => t(() => mod.go(arg("e"), arg("f")));
function R(o) { this.in = o } const d = r => t(() => r.in.go(arg("g"), arg("h")));
console.log(a(0)); console.log(a(1)); console.log(b(0)); console.log(b(1)); console.log(c()); mod = new P(3); console.log(c());
console.log(d(new R)); console.log(d(new R(null))); console.log(d(new R(new P(4))));
console.log(get(5).go(1, 2), log.join(""));
let r; const late = () => { r = undefined; return 1 };
r = new P(6); console.log(t(() => r.go(late(), arg("i"))), t(() => r.go(late(), arg("j"))), log.join(""));
