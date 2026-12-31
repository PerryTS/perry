// A binding declared as URLSearchParams or URL can hold any value at run time.
// Whether the access throws is not asserted, only that the program goes on.
const parse = (text: string): any => JSON.parse('{"v":' + text + "}").v;
const texts = ['""', '"a"', '"abcde"', '"abcdefgh"', "5", "1.1", "-2.5e-310", "true", "null", "{}", "[1]"];
const uses: Record<string, (v: any) => void> = {
  get: (v) => { const p: URLSearchParams = v; p.get("a"); },
  getAll: (v) => { const p: URLSearchParams = v; p.getAll("a"); },
  has: (v) => { const p: URLSearchParams = v; p.has("a"); p.has("a", "b"); },
  set: (v) => { const p: URLSearchParams = v; p.set("a", "b"); },
  append: (v) => { const p: URLSearchParams = v; p.append("a", "b"); },
  delete: (v) => { const p: URLSearchParams = v; p.delete("a"); p.delete("a", "b"); },
  sort: (v) => { const p: URLSearchParams = v; p.sort(); },
  size: (v) => { const p: URLSearchParams = v; p.size; },
  toString: (v) => { const p: URLSearchParams = v; p.toString(); },
  forEach: (v) => { const p: URLSearchParams = v; p.forEach(() => {}); },
  keys: (v) => { const p: URLSearchParams = v; for (const k of p.keys()) k.length; },
  pathname: (v) => { const u: URL = v; u.pathname = "/x"; },
  href: (v) => { const u: URL = v; u.href = "http://a/"; },
  read: (v) => { const u: URL = v; `${u.href}${u.origin}${u.protocol}${u.host}${u.port}${u.search}${u.hash}`; },
  hash: (v) => { const u: URL = v; u.hash = "x"; u.search = "a=b"; u.protocol = "ftp:"; u.host = "b"; },
  searchParams: (v) => { const u: URL = v; u.searchParams.get("a"); },
};
for (const name of Object.keys(uses)) {
  for (const text of texts) {
    try { uses[name](parse(text)); } catch {}
  }
  console.log(name, "goes on");
}
// The fields of another object stay as they are, and a write adds one.
for (const text of ['{"a":"http://x/","b":1.1,"c":"abcde"}', '{"a":[1],"b":{},"c":null}', '["http://x/","abcde",1.1]']) {
  const object = parse(text);
  for (const name of Object.keys(uses)) {
    if (["href", "hash", "pathname", "sort"].includes(name)) continue;
    try { uses[name](object); } catch {}
  }
  console.log(JSON.stringify(object));
  const url: URL = object;
  console.log(url.href, url.pathname, url.searchParams);
  url.href = "http://y/";
  url.pathname = "/p";
  console.log(url.href, url.pathname, JSON.stringify(object));
}
const real = new URL("http://a/b?c=d&c=e");
real.pathname = "/z";
real.searchParams.append("f", "g");
console.log(real.href, real.searchParams.getAll("c"), real.searchParams.size);
