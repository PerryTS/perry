// Regression test for #5437 (Next.js Wall #7b, dynamic PAGE routes 500 `Error: Invalid URL`): a
// minified bundle declares the SAME class name in several turbopack factory closures (Next.js's
// chunk has `class f{...}` three times). When a capturing child `class h extends f` is declared in ...
"use strict";
const MODS = { 85729: { NEXT_REQUEST_META: Symbol("next.req.meta") } };
const a = { i: (id) => MODS[id] };

// Factory A: a DECOY `class f` with NO method/url/body, declared FIRST so a
// naive by-name `extends f` resolution picks this one.
const modA = ((a) => {
  class f { constructor() { this.decoyA = 1; this.decoyB = 2; } }
  class q extends f { constructor() { super(); this.qf = 9; } }
  return { Q: q };
})(a);

// Factory B: the REAL base `class f` (method/url/body) + a capturing child
// `class h extends f`. Phase-1.5 renames this `f` to a unique name; the child's
// `extends f` must bind to THAT renamed class, not factory A's decoy.
const modB = ((a) => {
  var c, d = a.i(85729);
  class f { constructor(m, u, b) { this.method = m; this.url = u; this.body = b; } }
  class h extends f {
    static #a = (c = d.NEXT_REQUEST_META);
    constructor(req) {
      super(req.method.toUpperCase(), req.url, req);
      this._req = req;
      this.headers = req.headers;
      this.fetchMetrics = req.fetchMetrics;
      this[c] = req[d.NEXT_REQUEST_META] || {};
      this.streaming = false;
    }
  }
  return { NodeNextRequest: h };
})(a);

const make = (b) => new modB.NodeNextRequest(b);
const req = { method: "get", url: "/posts/123", headers: { a: 1 }, fetchMetrics: null };
const n = make(req);
console.log("url=" + n.url);
console.log("method=" + n.method);
