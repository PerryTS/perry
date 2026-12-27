// write() and end() of a closed socket hand their callback the error, on both
// sides of net and TLS, and 'close' says whether an error closed the socket.
import net from "node:net";
import tls from "node:tls";
import { readFileSync } from "node:fs";

const fixture = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("localhost-key.pem", fixture));
const cert = readFileSync(new URL("localhost-cert.pem", fixture));
const code = (e: any) => (e ? `${e.name}:${e.code}:${e.message}` : String(e));
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
async function run(kind: "net" | "tls", side: "client" | "server", how: string) {
  const log: string[] = [];
  let srvSock: any; let ready!: () => void; const both = new Promise<void>((r) => { let n = 0; ready = () => { if (++n === 2) r(); }; });
  const onConn = (s: any) => { srvSock = s; s.on("error", () => {}); s.resume(); ready(); };
  const server: any = kind === "net" ? net.createServer(onConn) : tls.createServer({ key, cert }, onConn);
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", () => r()));
  const port = server.address().port;
  const client: any = kind === "net" ? net.connect(port, "127.0.0.1", ready) : tls.connect({ port, host: "127.0.0.1", rejectUnauthorized: false }, ready);
  client.on("error", () => {}); client.resume();
  await both;
  const s = side === "client" ? client : srvSock; const peer = side === "client" ? srvSock : client;
  s.on("error", (e: any) => log.push("error " + code(e)));
  s.on("close", (h: any, ...r: any[]) => log.push("close " + h + " " + r.length));
  s.on("finish", () => log.push("finish")); s.on("end", () => log.push("end"));
  const cb = (n: string) => (e: any) => log.push(`cb ${n} ${code(e)}`);
  if (how === "destroy") { s.destroy(); log.push("ret " + s.write("a", cb("w1"))); await wait(30); }
  if (how === "destroyAfter") { s.destroy(); await wait(40); log.push("ret " + s.write("a", cb("w1"))); s.write("b", "utf8", cb("w2")); await wait(30); }
  if (how === "ended") { s.end("bye", cb("e0")); await wait(40); log.push("ret " + s.write("a", cb("w1"))); s.end(cb("e1")); s.end("z", cb("e2")); await wait(30); }
  if (how === "peerEnd") { peer.end(); await wait(40); log.push("ret " + s.write("a", cb("w1"))); await wait(20); s.end(cb("e1")); await wait(30); }
  if (how === "peerDestroy") { peer.destroy(); await wait(40); log.push("ret " + s.write("a", cb("w1"))); s.end(cb("e1")); await wait(30); }
  if (how === "peerReset") { peer.resetAndDestroy(); await wait(40); log.push("ret " + s.write("a", cb("w1"))); s.end(cb("e1")); await wait(30); }
  console.log(kind, side, how, s.destroyed, s.writable, s.errored && s.errored.code, "|", log.join(" ; "));
  client.destroy(); srvSock.destroy(); server.close();
}
(async () => {
  for (const kind of ["net", "tls"] as const) for (const side of ["client", "server"] as const)
    for (const how of ["destroy", "destroyAfter", "ended", "peerEnd", "peerDestroy", "peerReset"]) {
      // Node reads either the end or the reset from a TLS peer that is destroyed.
      if (kind === "tls" && (how === "peerReset" || how === "peerDestroy" && side === "server")) continue;
      await run(kind, side, how);
    }
})();
