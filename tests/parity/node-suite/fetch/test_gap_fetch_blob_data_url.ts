// fetch() of blob: and data: URLs (the Fetch standard's scheme fetch, as Node's undici does it).
const show = async (name: string, f: () => Promise<unknown>) => {
  try {
    console.log(name, await f());
  } catch (e: any) {
    console.log(name, "REJECT", e?.name, e?.message, "|", e?.cause?.name, e?.cause?.message, e?.cause?.code);
  }
};
const urlShape = (s: string) => s.replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/, "<id>");
const describe = async (r: Response) =>
  JSON.stringify({
    status: r.status,
    st: r.statusText,
    ok: r.ok,
    type: r.type,
    url: urlShape(r.url),
    redir: r.redirected,
    h: [...r.headers],
    body: await r.text(),
  });

const u = URL.createObjectURL(new Blob(["hello world"], { type: "text/plain" }));
const n = URL.createObjectURL(new Blob(["abc"]));
const e = URL.createObjectURL(new Blob([]));
const f = URL.createObjectURL(new File(["file body"], "a.txt", { type: "Text/HTML;Charset=UTF-8" }));

await show("get", async () => describe(await fetch(u)));
await show("notype", async () => describe(await fetch(n)));
await show("empty", async () => describe(await fetch(e)));
await show("file", async () => describe(await fetch(f)));
await show("blobtype", async () => {
  const b = await (await fetch(u)).blob();
  return b.type + " " + b.size;
});
await show("notype blobtype", async () => {
  const b = await (await fetch(n)).blob();
  return JSON.stringify(b.type) + b.size;
});
await show("get lowercase", async () => describe(await fetch(u, { method: "get" })));

// Range requests
for (const r of [
  "bytes=2-5",
  "bytes=-3",
  "bytes=6-",
  "bytes=0-0",
  "bytes=10-10",
  "bytes=0-99",
  "bytes=-99",
  "bytes=-0",
  "bytes = 1 - 2",
  "bytes=\t1-2",
  "bytes=5-2",
  "bytes=99-",
  "bytes=11-",
  "bytes=-",
  "bytes=1-2,4-5",
  "Bytes=1-2",
  "bytes=a-b",
  "items=1-2",
  "bytes=1-2 ",
  "bytes=00001-00002",
  "",
  " ",
]) {
  await show("range " + JSON.stringify(r), async () => describe(await fetch(u, { headers: { Range: r } })));
}
await show("range repeated", async () => {
  const h = new Headers();
  h.append("range", "bytes=1-2");
  h.append("range", "bytes=3-4");
  return describe(await fetch(u, { headers: h }));
});
await show("range empty blob", async () => describe(await fetch(e, { headers: { Range: "bytes=0-" } })));
await show("range suffix empty blob", async () => describe(await fetch(e, { headers: { Range: "bytes=-1" } })));

// URL forms
await show("fragment", async () => describe(await fetch(u + "#x")));
await show("query", async () => describe(await fetch(u + "?x")));
await show("request", async () => describe(await fetch(new Request(u))));
await show("urlobj", async () => describe(await fetch(new URL(u))));
await show("request range", async () => describe(await fetch(new Request(u, { headers: { range: "bytes=1-1" } }))));

// methods, revocation, errors
await show("post", async () => describe(await fetch(u, { method: "POST", body: "x" })));
await show("head", async () => describe(await fetch(u, { method: "HEAD" })));
await show("put", async () => describe(await fetch(u, { method: "PUT" })));
await show("connect", async () => describe(await fetch(u, { method: "CONNECT" })));
await show("bad method", async () => describe(await fetch(u, { method: "a b" })));
const p = fetch(u);
URL.revokeObjectURL(u);
await show("revoke after", async () => describe(await p));
await show("revoked", async () => describe(await fetch(u)));
await show("unknown", async () => describe(await fetch("blob:nodedata:nope")));
await show("not nodedata", async () => describe(await fetch("blob:http://x/abc")));
await show("aborted", async () => describe(await fetch(n, { signal: AbortSignal.abort() })));
await show("aborted data", async () => describe(await fetch("data:,x", { signal: AbortSignal.abort() })));

// binary round trip
const bin = new Uint8Array(256);
for (let i = 0; i < 256; i++) bin[i] = i;
const bu = URL.createObjectURL(new Blob([bin], { type: "application/octet-stream" }));
const sum = (a: Uint8Array) => {
  let s = 0;
  for (let i = 0; i < a.length; i++) s = (s * 31 + a[i] + i) % 1000000007;
  return a.length + ":" + s;
};
await show("bin arrayBuffer", async () => sum(new Uint8Array(await (await fetch(bu)).arrayBuffer())));
await show("bin bytes", async () => sum(await (await fetch(bu)).bytes()));
await show("bin blob", async () => {
  const b = await (await fetch(bu)).blob();
  return b.type + " " + sum(new Uint8Array(await b.arrayBuffer()));
});
await show("bin stream", async () => {
  const r = await fetch(bu);
  const reader = r.body!.getReader();
  const parts: Uint8Array[] = [];
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    parts.push(value);
  }
  const all = new Uint8Array(parts.reduce((a, p) => a + p.length, 0));
  let o = 0;
  for (const p of parts) {
    all.set(p, o);
    o += p.length;
  }
  return sum(all);
});
await show("bin clone", async () => {
  const r = await fetch(bu);
  const c = r.clone();
  return sum(new Uint8Array(await r.arrayBuffer())) + " " + sum(await c.bytes());
});
await show("bin range", async () => sum(await (await fetch(bu, { headers: { range: "bytes=250-" } })).bytes()));
await show("body used", async () => {
  const r = await fetch(bu);
  await r.arrayBuffer();
  const used = r.bodyUsed;
  try {
    await r.text();
    return "no throw";
  } catch (err: any) {
    return used + " " + err.name;
  }
});

// three's GLTFLoader: an embedded image as Blob -> object URL -> fetch -> blob -> bytes
await show("image round trip", async () => {
  const file = new Uint8Array(100003);
  let x = 7;
  for (let i = 0; i < file.length; i++) {
    x = (x * 1103515245 + 12345) & 0x7fffffff;
    file[i] = x >>> 16;
  }
  const url = URL.createObjectURL(new Blob([file], { type: "image/jpeg" }));
  const blob = await (await fetch(url)).blob();
  const back = new Uint8Array(await blob.arrayBuffer());
  return blob.type + " " + back.length + " " + (back.length === file.length && back.every((v, i) => v === file[i]));
});

// the Expect header is refused by the HTTP dispatcher only
const xu = URL.createObjectURL(new Blob(["x"]));
await show("expect blob", async () => (await fetch(xu, { headers: { expect: "100-continue" } })).status);
await show("expect data", async () => (await fetch("data:,x", { headers: { expect: "100-continue" } })).status);
await show("credentials ftp", async () => (await fetch("ftp://u:p@x/")).status);
await show("connect ftp", async () => (await fetch("ftp://x/", { method: "CONNECT" })).status);
await show("connect data", async () => (await fetch("data:,x", { method: "CONNECT" })).status);
await show("huge range start", async () => (await fetch(xu, { headers: { range: "bytes=99999999999999999999999-" } })).status);
await show("huge range suffix", async () =>
  (await fetch(xu, { headers: { range: "bytes=-99999999999999999999999" } })).headers.get("content-range"),
);
await show("head body", async () => {
  const r = await fetch("data:,x", { method: "HEAD" });
  return String(r.body) + " " + r.bodyUsed;
});
await show("settles later", async () => {
  let settled = false;
  const pending = fetch("data:,x").then(() => (settled = true));
  await null;
  const early = settled;
  await pending;
  return early + " " + settled;
});

// large blob, response independent of the blob's registration
const big = new Uint8Array(20 * 1024 * 1024);
for (let i = 0; i < big.length; i += 4096) big[i] = (i / 4096) & 255;
const bigu = URL.createObjectURL(new Blob([big]));
await show("big", async () => {
  const r = await fetch(bigu);
  URL.revokeObjectURL(bigu);
  const a = new Uint8Array(await r.arrayBuffer());
  let s = 0;
  for (let i = 0; i < a.length; i += 4096) s += a[i];
  return a.length + " " + s + " " + r.headers.get("content-length");
});

// data: URLs
for (const d of [
  "data:text/plain;base64,aGk=",
  "data:,a%20b",
  "data:,",
  "data:text/html,<p>x</p>",
  "data:text/plain;charset=UTF-8;foo=bar,x",
  "data:TEXT/PLAIN;CHARSET=utf-8,x",
  "data:text/plain;charset=\"utf-8\",x",
  "data:text/plain;a=\"b;c\";d=e,x",
  "data:text/plain;bad param;x=y,z",
  "data:image/svg+xml;utf8,<svg/>",
  "data:;base64,aGk=",
  "data:;charset=utf-8,x",
  "data:nonsense,x",
  "data:text/plain ;base64,aGk=",
  "data:text/plain;BASE64,aGk=",
  "data:text/plain; base64 ,aGk=",
  "data:text/plain;base64,aG k=",
  "data:text/plain;base64,aGk",
  "data:text/plain;base64,aGk==",
  "data:text/plain;base64,a",
  "data:text/plain;base64,a%47k=",
  "data:text/plain;base64,!!",
  "data:,%FF%00%e9",
  "data:,x#frag",
  "data:,a?b",
  "data:  text/plain  ,x",
  "data:text/plain;x=\"\\\"q\",x",
  "DATA:,upper",
  "data:application/json,{\"a\":1}",
]) {
  await show("data " + JSON.stringify(d), async () => describe(await fetch(d)));
}
await show("data binary", async () => {
  const r = await fetch("data:application/octet-stream;base64,AP8Q");
  return [...new Uint8Array(await r.arrayBuffer())].join(",");
});
await show("data blob", async () => {
  const b = await (await fetch("data:image/png;base64,iVBORw0KGgo=")).blob();
  return b.type + " " + b.size;
});
await show("data post", async () => describe(await fetch("data:,x", { method: "POST", body: "y" })));
await show("data head", async () => describe(await fetch("data:,x", { method: "HEAD" })));
await show("data range", async () => describe(await fetch("data:,hello", { headers: { range: "bytes=1-2" } })));
await show("data request", async () => describe(await fetch(new Request("data:,req"))));
await show("data json", async () => JSON.stringify(await (await fetch("data:application/json,{\"a\":[1,2]}")).json()));
await show("data bad", async () => describe(await fetch("data:nocomma")));
await show("data bad base64", async () => describe(await fetch("data:;base64,a")));
await show("about", async () => describe(await fetch("about:blank")));
await show("about other", async () => describe(await fetch("about:srcdoc")));
await show("file", async () => describe(await fetch("file:///etc/hosts")));
await show("ftp", async () => describe(await fetch("ftp://x/")));
await show("javascript", async () => describe(await fetch("javascript:1")));
