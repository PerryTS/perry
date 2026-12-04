// URL getters after setters, and origin for the special and opaque cases.

const show = (u: URL) =>
  console.log(
    JSON.stringify([
      u.href, u.origin, u.protocol, u.username, u.password, u.host,
      u.hostname, u.port, u.pathname, u.search, u.hash,
    ]),
  );

const u = new URL("https://user:pw@example.com:8443/a/b?x=1#f");
show(u);
u.port = "443";
show(u);
u.username = "";
u.password = "";
show(u);
u.hostname = "other.test";
show(u);
u.host = "h2.test:8080";
show(u);
u.protocol = "http:";
show(u);
u.port = "80";
show(u);
u.pathname = "/p q";
show(u);
u.search = "?a=b c";
show(u);
u.hash = "h";
show(u);
u.href = "wss://w.example:9000/s";
show(u);
u.protocol = "ws:";
show(u);
u.searchParams.append("k", "v");
show(u);
u.search = "";
show(u);

for (const s of [
  "http://example.com:80/",
  "https://example.com:443/x",
  "http://example.com:8080/",
  "ftp://f.example:21/",
  "ws://w.example:80/",
  "http://[::1]:3000/",
  "https://[2001:db8::1]/",
  "http://[::ffff:1.2.3.4]:80/",
  "http://u:p@h.example/",
  "http://u@h.example:81/",
  "file:///tmp/x",
  "file://host/share",
  "blob:https://b.example:8443/uuid",
  "blob:http://b.example/uuid",
  "blob:file:///x",
  "blob:not-a-url",
  "data:text/plain,hi",
  "mailto:a@b.example",
  "web+demo://h/x",
  "HTTP://UPPER.EXAMPLE/",
  "http://xn--nxasmq6b.example/",
  "http://0x7f.1/",
]) {
  const x = new URL(s);
  console.log(s, "->", x.origin, "|", x.host, "|", x.port, "|", x.href);
}

const base = new URL("../q?z#y", "http://b.example:8000/a/b/c");
show(base);
const v = new URL("http://h.example/");
v.port = "99999";
show(v);
v.host = "[::2]:81";
show(v);
