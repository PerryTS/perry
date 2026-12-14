// Regression test for #5437 (Next.js dynamic PAGE routes 500 `Error: Invalid URL`): a minified
// class constructor collapses every field assignment into ONE comma-`Seq` expression statement —
// Next.js's `BaseNextRequest` is `constructor(a,b,c){this.method=a,this.url=b,this.body=c}`.
var c, d = { META: Symbol("meta") };
class f { constructor(a, b, c) { this.method = a, this.url = b, this.body = c } }
class h extends f {
  static #a = (c = d.META);
  constructor(req) {
    var b;
    super(req.method.toUpperCase(), req.url, req),
      this._req = req,
      this.headers = req.headers,
      this.fetchMetrics = null,
      this[c] = req.meta,
      this.streaming = false;
  }
}
const req = { method: "get", url: "/abc", headers: { a: 1 }, meta: 1 };
const n = new h(req);
console.log("method=" + n.method);
console.log("url=" + n.url);
console.log("body?" + (!!n.body));
console.log("streaming=" + n.streaming);
