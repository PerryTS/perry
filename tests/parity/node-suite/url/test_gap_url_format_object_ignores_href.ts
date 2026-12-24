// url.format(object) builds the text from the object's parts; its `href` is
// never read. A program that parses a URL, changes `pathname` and formats it
// (Next.js redirects) got the unchanged URL back.
import url from "node:url";

const show = (label: string, value: any) => console.log(label.padEnd(16), url.format(value));

show("href only", { href: "/stale" });
show("href + pathname", { href: "/:path+", pathname: "/api/echo", hash: "", search: "" });
show("host + href", { host: "h", href: "zz" });
const parsed: any = url.parse("http://u:p@h:8/x?y=1#z");
parsed.pathname = "/changed";
show("parsed", parsed);
show("spread", { ...url.parse("/x?y=1#z"), pathname: "/changed" });
for (const text of ["mailto:a@b.c", "javascript:alert('x')", "//h/p", "/a?b", "http://h", "x", "file:///a", "http://a@b@c/", "HTTP://H:80/A b", "?q#h"]) {
  const parts = url.parse(text);
  console.log(text.padEnd(22), url.format(parts), url.format(parts) === parts.href);
}

const cases: any[] = [
  { query: "a=1" },
  { query: { a: [1, 2], b: "x y" } },
  { query: {} },
  { query: { n: null, u: undefined, t: true, x: NaN, o: {}, e: [], z: 0, s: "", big: 1.5 } },
  { search: "a=1", query: { b: 2 } },
  { hash: "h", pathname: "p#?q" },
  { host: "h", slashes: true, pathname: "x" },
  { protocol: "http", hostname: "::1", port: 8 },
  { protocol: "file", pathname: "/x" },
  { protocol: "mailto", auth: "a", host: "b" },
  { port: 3, hostname: "h" },
  { protocol: "http:", host: "h", slashes: false },
  { auth: "a:b@c", host: "h" },
  { hostname: null, pathname: undefined },
  { pathname: 5, port: 0, hostname: "h" },
  {},
];
for (const value of cases) console.log(JSON.stringify(value), url.format(value));

const whatwg = new URL("http://h/x?y#z");
console.log(url.format(whatwg), url.format(whatwg, { search: false, fragment: false }));
