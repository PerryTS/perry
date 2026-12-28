// A field whose value HTTP/2 does not allow is left out, on either side.
import http2 from "node:http2";
const vals: [string, any][] = [["cr", "a\rb"], ["lf", "a\nb"], ["crlf", "a\r\nb"], ["x01", "a\x01b"], ["del", "a\x7fb"], ["euro", "\u20ac"], ["wide", "\u010aZ"], ["e9", "\u00e9"], ["tab", "a\tb"], ["lead", " a "], ["empty", ""], ["arr", ["p", "q\r\nr"]], ["arr2", ["p", "q"]], ["num", 5], ["tail", "ok\r\nx-inj: 1"]];
for (const [n, v] of vals) for (const api of ["stream", "compat", "request"]) {
  const srv = http2.createServer(); srv.on("sessionError", (e) => console.log("sess", e.message));
  if (api === "stream") srv.on("stream", (s: any) => { s.on("error", (e: any) => console.log(n, "serr", e.code)); try { s.respond({ ":status": 200, "x-v": v, "x-ok": "1" }); s.end("body"); } catch (e: any) { console.log(n, api, "throws", e.code, e.message); s.close(); } });
  else if (api === "compat") srv.on("request", (_q: any, r: any) => { try { r.setHeader("x-v", v); r.setHeader("x-ok", "1"); r.end("body"); } catch (e: any) { console.log(n, api, "throws", e.code, e.message); r.stream.close(); } });
  else srv.on("stream", (s: any, h: any) => { console.log(n, "server got", JSON.stringify(h["x-v"]), h["x-ok"]); s.respond({}); s.end("body"); });
  await new Promise<void>((r) => srv.listen(0, "127.0.0.1", () => r()));
  const c = http2.connect("http://127.0.0.1:" + (srv.address() as any).port); c.on("error", (e: any) => console.log("cerr", e.code));
  await new Promise<void>((r) => { let b = ""; let q: any; try { q = c.request(api === "request" ? { "x-v": v, "x-ok": "1" } : {}); } catch (e: any) { console.log(n, api, "throws", e.code); return r(); }
    q.on("response", (h: any) => console.log(n, api, "resp", JSON.stringify(h["x-v"]), h["x-ok"], h["x-inj"])); q.on("data", (d: any) => { b += d; }); q.on("error", (e: any) => console.log(n, api, "err", e.code, e.message)); q.on("close", () => { console.log(n, api, "close", b, q.rstCode); r(); }); });
  c.destroy(); srv.close();
}
