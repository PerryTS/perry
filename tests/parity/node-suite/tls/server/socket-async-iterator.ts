// `for await` reads both ends of a TLS connection, paused or not.
import * as fs from "node:fs";
import * as tls from "node:tls";
import { join } from "node:path";

const fixtures = join(import.meta.dirname, "../fixtures");
const cert = fs.readFileSync(join(fixtures, "localhost-cert.pem"));
const key = fs.readFileSync(join(fixtures, "localhost-key.pem"));
const sleep = (ms: number) => new Promise((done) => setTimeout(done, ms));
type Use = (socket: any, log: (text: string) => void) => Promise<void>;
const read: Use = async (s, log) => { for await (const d of s) log("got " + d); log("done"); };
const uses: [string, Use][] = [
  ["flowing", read],
  ["paused", async (s, log) => { s.pause(); await read(s, log); }],
  ["paused, later", async (s, log) => { s.pause(); await sleep(30); await read(s, log); }],
  ["slow body", async (s, log) => { for await (const d of s) { log("got " + d); await sleep(150); log("waiting " + (s.readableLength || 0)); } log("done"); }],
  ["break", async (s, log) => { s.pause(); for await (const d of s) { log("got " + d); break; } log("destroyed " + s.destroyed); }],
  ["throw", async (s, log) => {
    try { for await (const d of s) { log("got " + d); throw new Error("mine"); } } catch (e: any) { log(e.message); }
    log("destroyed " + s.destroyed);
  }],
  ["destroy inside", async (s, log) => {
    try { for await (const d of s) { log("got " + d); s.destroy(); } } catch (e: any) { log(e.code); }
  }],
  ["listener too", async (s, log) => { s.on("data", (d: any) => log("data " + d)); await read(s, log); }],
];
for (const [name, use] of uses) {
  for (const accepted of [true, false]) {
    const log: string[] = [];
    const over = Promise.withResolvers<void>();
    const reader = (s: any) => { s.on("error", () => {}); use(s, (text) => log.push(text)).then(over.resolve, over.reject); };
    const writer = (s: any) => { s.on("error", () => {}); s.write("one"); setTimeout(() => s.end("two"), 70); };
    const server = tls.createServer({ cert, key }, accepted ? reader : writer);
    await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
    const client: any = tls.connect({ port: (server.address() as any).port, host: "127.0.0.1", rejectUnauthorized: false },
      () => (accepted ? writer : reader)(client));
    client.on("error", () => {});
    await over.promise;
    console.log(name, accepted ? "accepted:" : "client:", log.join(" | "));
    client.destroy();
    server.close();
  }
}
