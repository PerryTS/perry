// `for await` over a socket that already closed settles: it rejects when the
// socket closed before its end, and finishes when the end was read.
import * as fs from "node:fs";
import * as net from "node:net";
import * as tls from "node:tls";
import { join } from "node:path";

const fixtures = join(import.meta.dirname, "../../tls/fixtures");
const cert = fs.readFileSync(join(fixtures, "localhost-cert.pem"));
const key = fs.readFileSync(join(fixtures, "localhost-key.pem"));
const uses: [string, (s: any) => Promise<void>][] = [
  ["break", async (s) => { for await (const _ of s) break; }],
  ["throw", async (s) => { try { for await (const _ of s) throw new Error("mine"); } catch {} }],
  ["destroy", async (s) => { s.destroy(); }],
  ["destroy(error)", async (s) => { s.destroy(new Error("mine")); }],
  ["read to the end", async (s) => { for await (const _ of s); }],
];
for (const secure of [false, true]) {
  for (const [name, use] of uses) {
    const accept = (s: any) => { s.on("error", () => {}); s.write("one"); setTimeout(() => s.end("two"), 20); };
    const server: net.Server = secure ? tls.createServer({ cert, key }, accept) : net.createServer(accept);
    await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
    const options = { port: (server.address() as any).port, host: "127.0.0.1", rejectUnauthorized: false };
    const socket: any = secure ? tls.connect(options) : net.connect(options);
    socket.on("error", () => {});
    const closed = new Promise((done) => socket.on("close", done));
    await new Promise((done) => socket.on(secure ? "secureConnect" : "connect", done));
    await use(socket);
    socket.end();
    await closed;
    const again = (async () => {
      try { for await (const _ of socket); return "finished"; } catch { return "rejected"; }
    })();
    const waited = new Promise((done) => setTimeout(done, 1500, "never settled"));
    console.log(secure ? "tls" : "net", name + ":", socket.destroyed, await Promise.race([again, waited]));
    server.close();
  }
}
process.exit(0);
