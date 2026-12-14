// @ts-nocheck
export {};
// Rule ONCE: a wrapper callback that is created per factory call is NOT run
// once: two class objects, instances mixed, fields added in different orders.
var __commonJS = (cb, mod) => () => (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);

function mk(order) {
  return __commonJS(function (exports) {
    class P {
      constructor(a, b) {
        if (order) { this.x = a; this.y = b; } else { this.y = b; this.x = a; }
      }
      sum() { return this.x * 10 + this.y; }
    }
    exports.P = P;
  });
}
const A = mk(true)().P;
const B = mk(false)().P;
const items = [new A(1, 2), new B(3, 4), new A(5, 6), new B(7, 8)];
for (const o of items) {
  console.log(o.x, o.y, o.sum(), Object.keys(o).join(","), o instanceof A, o instanceof B);
}
console.log(A === B);

// The same wrapper, required many times from one call: one class object.
var require_q = __commonJS(function (exports) {
  class Q {
    constructor(v) { this.v = v; this.w = v + 1; }
    get both() { return this.v + "/" + this.w; }
  }
  exports.Q = Q;
});
const qs = [];
for (let i = 0; i < 4; i++) qs.push(new (require_q().Q)(i));
console.log(qs.map((q) => q.both).join(" "), require_q().Q === require_q().Q);

// A factory called in a loop: a class per iteration.
const made = [];
for (let i = 0; i < 3; i++) {
  const r = __commonJS(function (exports) {
    class R { constructor() { if (i % 2) { this.b = i; this.a = -i; } else { this.a = i; this.b = -i; } } }
    exports.R = R;
  });
  made.push(r().R);
}
const rs = made.map((R) => new R());
console.log(rs.map((r) => Object.keys(r).join("") + r.a + r.b).join(" "), made[0] === made[1]);
