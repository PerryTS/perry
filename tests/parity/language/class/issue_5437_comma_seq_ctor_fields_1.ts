// Regression test for #5437 (Next.js dynamic PAGE routes 500 `Error: Invalid URL`): a minified
// class constructor collapses every field assignment into ONE comma-`Seq` expression statement —
// Next.js's `BaseNextRequest` is `constructor(a,b,c){this.method=a,this.url=b,this.body=c}`.
class f { constructor(a, b, c) { this.method = a, this.url = b, this.body = c } }
const x = new f("GET", "/posts/123", null);
console.log("url=" + x.url);
console.log("method=" + x.method);
console.log("keys=" + Object.keys(x).join(","));
