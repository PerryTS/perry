// @ts-nocheck
export {};
// Rule ONCE: a circular require sees the partial exports and does not run
// the body again; a helper that switches its flag off AFTER the call runs
// the body again on a re-entrant require (two class objects).
var __commonJS = (cb, mod) => () => (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);
var log = [];
var require_a = __commonJS(function (exports) {
  log.push("a start");
  exports.early = 1;
  var again = require_a();
  log.push("again early=" + again.early + " Foo=" + typeof again.Foo);
  class Foo { constructor(v) { this.v = v; this.w = v * 2; } }
  exports.Foo = Foo;
  log.push("a end");
});
const { Foo } = require_a();
const f = new Foo(3);
console.log(log.join("|"), f.v, f.w, require_a().Foo === Foo, Object.keys(f).join());

// Switch-off after the call: the re-entrant require runs the body twice.
var Late = (cb, mod) => () => (mod || (cb({ exports: {} }), mod = { exports: {} }), mod.exports);
var depth = 0;
var seen = [];
var require_b = Late(function (m) {
  depth++;
  class K {
    constructor(n) {
      if (n % 2) { this.p = n; this.q = n + 1; } else { this.q = n + 1; this.p = n; }
    }
  }
  seen.push(K);
  if (depth < 2) require_b();
});
require_b();
const ks = seen.map((K, i) => new K(i));
for (const k of ks) console.log(k.p, k.q, Object.keys(k).join(","));
console.log(seen.length, seen[0] === seen[1], ks[0] instanceof seen[1]);
