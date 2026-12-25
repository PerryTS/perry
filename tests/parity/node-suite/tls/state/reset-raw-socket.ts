// The raw socket under tls.connect({ socket }) can be reset; the TLS one cannot.
import * as fs from "node:fs";
import * as net from "node:net";
import * as tls from "node:tls";
import { once } from "node:events";
import { join } from "node:path";

const fixtures = join(import.meta.dirname, "../fixtures");
const cert = fs.readFileSync(join(fixtures, "localhost-cert.pem"));
const key = fs.readFileSync(join(fixtures, "localhost-key.pem"));
const sleep = (ms: number) => new Promise((done) => setTimeout(done, ms));

async function run(title: string, secure: boolean, body: (raw: any, wrap: () => any, reset: (s: any) => void) => Promise<void>) {
  const log: string[] = [];
  let peer = "";
  const accept = (s: any) => { s.resume(); s.on("error", (e: any) => { if (!secure) peer = e.code; }); };
  const server: any = secure ? tls.createServer({ cert, key }, accept) : net.createServer(accept);
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const raw: any = net.connect(server.address().port, "127.0.0.1");
  const watch = (name: string, s: any) => {
    for (const event of ["connect", "secureConnect", "close"]) s.on(event, () => log.push(name + " " + event));
    s.on("error", (e: any) => log.push(name + " " + e.code));
  };
  watch("raw", raw);
  const wrap = () => { const outer = tls.connect({ socket: raw, rejectUnauthorized: false }); watch("outer", outer); return outer; };
  const reset = (s: any) => { try { log.push(`returned ${s.resetAndDestroy() === s} ${s.destroyed}`); } catch (e: any) { log.push(e.code); } };
  await body(raw, wrap, reset);
  await sleep(60);
  log.push("destroyed " + raw.destroyed);
  raw.destroy();
  server.close();
  console.log(title + ":", log.join(" | "), peer);
}
await run("handshake pending", false, async (raw, wrap, reset) => { await once(raw, "connect"); wrap(); await sleep(20); reset(raw); });
await run("same turn", false, async (raw, wrap, reset) => { await once(raw, "connect"); await sleep(20); wrap(); reset(raw); });
await run("secure", true, async (raw, wrap, reset) => { await once(raw, "connect"); await once(wrap(), "secureConnect"); reset(raw); reset(raw); });
await run("wrapped while connecting", true, async (raw, wrap, reset) => { await once(wrap(), "secureConnect"); reset(raw); });
await run("the TLS socket", true, async (raw, wrap, reset) => {
  await once(raw, "connect"); const outer = wrap(); await once(outer, "secureConnect"); reset(outer); outer.destroy();
});
await run("the TLS socket, connecting", true, async (_raw, wrap, reset) => { const outer = wrap(); reset(outer); outer.destroy(); });
