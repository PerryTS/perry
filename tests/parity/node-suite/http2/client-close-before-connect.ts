// A request closed before the session is connected is sent and then reset;
// a destroyed one is not sent.
import http2 from "node:http2"; 
const w = (ms: number) => new Promise((r) => setTimeout(r, ms));
for (const [n, f] of [["close", (q: any) => q.close()], ["close8", (q: any) => q.close(8)], ["close2", (q: any) => q.close(2, () => console.log("cb"))], ["destroy", (q: any) => q.destroy()], ["destroy err", (q: any) => q.destroy(new Error("x"))], ["ac", null], ["end close", (q: any) => { q.end("body"); q.close(8); }]] as [string, any][]) for (const late of [false]) {
  const srv = http2.createServer(); const log: string[] = [];
  srv.on("stream", (st: any, h: any) => { st.on("error", (e: any) => log.push("s-error " + e.code)); log.push("s-stream " + h[":path"] + " " + h["x-a"] + " " + st.rstCode); st.on("aborted", () => log.push("s-aborted")); st.on("close", () => log.push("s-close " + st.rstCode)); if (h[":path"] === "/ok") { st.respond({}); st.end("ok"); } });
  await new Promise<void>((r) => srv.listen(0, "127.0.0.1", () => r()));
  const c = http2.connect("http://127.0.0.1:" + (srv.address() as any).port); if (late) await new Promise<void>((r) => c.on("remoteSettings", () => r()));
  const ac = new AbortController(); const q: any = c.request({ ":path": "/x", ":method": "POST", "x-a": "1" }, n === "ac" ? { signal: ac.signal } : {});
  q.on("error", (e: any) => log.push("c-error " + e.code)); q.on("close", () => log.push("c-close " + q.rstCode + " " + q.aborted + " " + q.destroyed)); q.on("aborted", () => log.push("c-aborted")); q.on("ready", () => log.push("c-ready"));
  if (f) f(q); else ac.abort(); log.push("sync " + q.closed + " " + q.destroyed + " " + q.rstCode + " " + q.pending);
  await w(60); const k: any = c.request({ ":path": "/ok" }); k.resume(); await Promise.race([new Promise<void>((r) => k.on("close", () => r())), w(500)]); log.push("ok id " + k.id);
  console.log(n, late, log.join("; ")); c.destroy(); srv.close(); await w(5);
}
