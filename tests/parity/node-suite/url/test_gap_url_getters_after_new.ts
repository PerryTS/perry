// URL attribute getters read straight off `new URL(...)` births (the reads
// whole-program facts prove: every receiver a URL, the getter locked by
// DEC 250): absolute, with a base, relative forms, after a setter or an href
// store, and `searchParams` identity.
function show(tag: string, u: URL): void {
  console.log(tag, u.href, u.origin, u.protocol, u.username, u.password, u.host, u.hostname, u.port, u.pathname, u.search, u.hash);
}
const base = new URL("https://user:pw@example.com:8443/a/b/c?x=1#top");
show("base", base);
const rels = ["d", "./d/e", "../up", "/root", "?q=2", "#frag", "//other.org/p", "", "..", "x?y=1#z"];
for (const r of rels) {
  const u = new URL(r, base);
  show("rel " + JSON.stringify(r), u);
}
const withStrBase = new URL("/api/hello?name=perry", "http://127.0.0.1:3000");
show("strbase", withStrBase);
const m = new URL("http://n/index");
show("m0", m);
m.href = "https://example.org:9000/p/q?k=v#h";
show("m1", m);
m.pathname = "/other path";
m.search = "?a=1&b=2";
m.hash = "x";
show("m2", m);
m.host = "h.test:81";
show("m3", m);
const sp = m.searchParams;
console.log("sp same", sp === m.searchParams, sp.get("a"), sp.get("b"), sp.size);
sp.append("c", "3");
console.log("sp after append", m.search, m.href, m.searchParams === sp);
m.search = "?z=9";
console.log("sp after search", sp.get("z"), sp.get("a"), m.searchParams === sp, sp.size);
let acc = 0;
let last = "";
for (let i = 0; i < 50; i++) {
  const u = i & 1 ? new URL("/a/b?x=" + i + "#h", "http://n") : new URL("http://n/index");
  acc += u.pathname.length + u.search.length + u.href.length + u.searchParams.size;
  last = u.origin + "|" + u.hash;
}
console.log("loop", acc, last);
