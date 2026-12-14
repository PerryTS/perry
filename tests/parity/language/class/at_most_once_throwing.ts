// @ts-nocheck
export {};
// Rule ONCE: a wrapper body that throws on the first call is not run again
// (the flag is switched off before the call); the class it made is kept.
var __commonJS = (cb, mod) => () => (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);
var runs = 0;
var require_t = __commonJS(function (exports) {
  runs++;
  class T { constructor(a) { this.a = a; this.b = a + 1; } }
  exports.T = T;
  if (runs === 1) throw new Error("boom");
  exports.late = 1;
});
try { require_t(); } catch (e) { console.log("caught", e.message); }
const ex = require_t();
console.log(runs, typeof ex.T, ex.late);
const t = new ex.T(4);
console.log(t.a, t.b, Object.keys(t).join());

// esm form: the error is kept and rethrown, the body not run again.
var __esmMin = (fn, res, err) => () => { if (err) throw err[0]; try { return fn && (res = fn(fn = 0)), res; } catch (e) { throw err = [e], e; } };
var U;
var uruns = 0;
var init_u = __esmMin(() => {
  uruns++;
  class UU { constructor() { this.p = 1; this.q = 2; } }
  U = UU;
  throw new Error("esm boom");
});
for (let i = 0; i < 2; i++) { try { init_u(); } catch (e) { console.log("esm", i, e.message); } }
const u = new U();
console.log(uruns, u.p, u.q, Object.keys(u).join());

// rollup form: a throwing region is not entered again.
var x = {};
var hasRequiredX;
var xruns = 0;
function requireX() {
  if (hasRequiredX) return x;
  hasRequiredX = 1;
  xruns++;
  class V { constructor(n) { this.n = n; this.m = -n; } }
  x.V = V;
  throw new Error("region boom");
}
for (let i = 0; i < 2; i++) { try { requireX(); console.log("returned", typeof requireX().V); } catch (e) { console.log("rollup", i, e.message); } }
const v = new x.V(5);
console.log(xruns, v.n, v.m, Object.keys(v).join());

// A helper that switches the flag back on when the body throws: run again.
var Retry = (cb, mod) => () => { try { mod || cb((mod = { exports: {} }).exports, mod); } catch (e) { mod = undefined; throw e; } return mod.exports; };
var rruns = 0;
var classes = [];
var require_r = Retry(function (exports) {
  rruns++;
  class W { constructor() { if (rruns === 1) { this.i = 1; this.j = 2; } else { this.j = 2; this.i = 1; } } }
  classes.push(W);
  exports.W = W;
  if (rruns === 1) throw new Error("retry boom");
});
try { require_r(); } catch (e) { console.log("retry", e.message); }
const W2 = require_r().W;
const ws = classes.map((C) => new C());
console.log(rruns, classes.length, classes[0] === W2, ws.map((w) => Object.keys(w).join("")).join(" "));
