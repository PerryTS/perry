// A silent connection ends by server.timeout, server.setTimeout, or the timeout of its request or response.
import http from "node:http"; import net from "node:net";
const t0 = () => performance.now();
async function one(name: string, set: (s: http.Server, L: (x: string) => void) => void, client: (c: net.Socket) => void, handler?: any) {
  const log: string[] = []; const srv = http.createServer(handler ?? ((q: any, r: any) => r.end("ok"))); set(srv, (x) => log.push(x));
  await new Promise<void>((r) => srv.listen(0, "127.0.0.1", r));
  const s0 = t0(); const c = net.connect((srv.address() as any).port, "127.0.0.1"); client(c); let n = 0; c.on("data", (d) => (n += d.length)); c.on("error", (e: any) => log.push("cerr " + e.code));
  await Promise.race([new Promise<void>((r) => c.on("close", () => { log.push("closed ~" + Math.round((t0() - s0) / 100) * 100); r(); })), new Promise<void>((r) => setTimeout(() => { log.push("still open"); r(); }, 900))]);
  c.destroy(); srv.close(); (srv as any).closeAllConnections(); console.log(name, "|", log.join(" > "), "| got", n > 0);
}
const get = (c: net.Socket) => c.write("GET / HTTP/1.1\r\nHost: a\r\n\r\n");
await one("timeout prop idle", (s) => { s.timeout = 200; }, () => {});
await one("setTimeout idle", (s) => { s.setTimeout(200); }, () => {});
await one("setTimeout cb idle", (s, L) => { s.setTimeout(200, (k: any) => { L("cb " + (k instanceof net.Socket) + " " + typeof k.destroy); k.destroy(); }); }, () => {});
await one("on timeout, not closed", (s, L) => { s.timeout = 200; s.on("timeout", () => L("ev")); }, () => {});
await one("request then idle, keepalive 5000", (s) => { s.timeout = 300; }, get);
await one("slow handler", (s, L) => { s.setTimeout(200); }, get, (q: any, r: any) => { q.on("aborted", () => {}); });
await one("slow handler req.setTimeout", (s) => {}, get, (q: any, r: any) => { r.setTimeout(200, () => { r.end("late"); }); });
await one("slow handler res timeout no cb", (s) => {}, get, (q: any, r: any) => { r.setTimeout(200); });
await one("res.on timeout with server.timeout", (s, L) => { s.setTimeout(200, () => L("server ev")); }, get, (q: any, r: any) => { r.on("timeout", () => { r.end("t"); }); });
await one("half head", (s) => { s.timeout = 200; }, (c) => c.write("GET / HT"));
await one("activity keeps", (s) => { s.timeout = 300; s.keepAliveTimeout = 0; }, (c) => { get(c); setTimeout(() => get(c), 200); setTimeout(() => get(c), 400); });
await one("timeout 0", (s) => { s.timeout = 0; }, () => {});
{ const s = http.createServer(); console.log(s.timeout, s.setTimeout(5) === s, s.timeout, s.listenerCount("timeout")); s.setTimeout(6, () => {}); console.log(s.timeout, s.listenerCount("timeout")); }
