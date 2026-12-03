// URL setters (WHATWG URL 6.1) stored through a URL a field holds
// (`this.url.hash = v`, perry-web browser.ts): the store finds the accessor on
// URL.prototype and runs the setter, and later reads of the URL and of its
// searchParams see the new value. href's setter throws a TypeError on a
// string that does not parse, and leaves the URL as it was.
class Loc {
  url: URL;
  constructor(u: string) {
    this.url = new URL(u);
  }
  set hash(v: string) {
    this.url.hash = v;
  }
  get hash(): string {
    return this.url.hash;
  }
  go(k: string, v: string) {
    this.url.search = v;
    this.url.pathname = k;
    return this.url.href;
  }
}
const l = new Loc("http://a.example/p?q=1#h");
l.hash = "#x";
console.log(l.hash, l.url.href);
console.log(l.go("/next", "?a=1&b=2"), l.url.searchParams.get("a"), l.url.searchParams.get("b"));
const u: any = l.url;
u.protocol = "https:";
u.host = "b.example:8080";
u.port = "9090";
u.hostname = "c.example";
u.username = "me";
u.password = "pw";
console.log(u.href, u.origin, u.port);
u.search = { toString: () => "?z=9" } as any;
console.log(u.search, u.searchParams.get("z"));
try {
  u.href = "not a url";
} catch (e) {
  console.log((e as Error).name, u.href);
}
u.href = "http://d.example/r?k=v#f";
console.log(u.href, u.hash, u.searchParams.get("k"));
const plain = new URL("http://e.example/");
plain.hash = "#x";
plain.search = "?a=1";
console.log(plain.href, plain.searchParams.get("a"));
