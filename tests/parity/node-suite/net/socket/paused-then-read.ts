// A paused socket is read by `for await` and by pipe() as in Node.
import * as net from "node:net";
import { PassThrough } from "node:stream";

const sleep = (ms: number) => new Promise((done) => setTimeout(done, ms));
type Use = (socket: any, log: (text: string) => void) => Promise<void>;
const read: Use = async (s, log) => { for await (const d of s) log("got " + d); log("done"); };
const uses: [string, Use][] = [
  ["for await at once", read],
  ["for await later", async (s, log) => { await sleep(30); await read(s, log); }],
  ["for await after the end", async (s, log) => { await sleep(120); let n = 0; for await (const d of s) n += d.length; log("bytes " + n); }],
  ["break", async (s, log) => { await sleep(30); for await (const d of s) { log("got " + d); break; } log("destroyed " + s.destroyed); }],
  ["throw", async (s, log) => {
    try { for await (const d of s) { log("got " + d); throw new Error("mine"); } } catch (e: any) { log(e.message); }
    log("destroyed " + s.destroyed);
  }],
  ["destroy inside", async (s, log) => {
    try { for await (const d of s) { log("got " + d); s.destroy(); } } catch (e: any) { log(e.code); }
  }],
  ["slow body", async (s, log) => { for await (const d of s) { log("got " + d); await sleep(150); log("waiting " + s.readableLength); } log("done"); }],
  ["encoding", async (s, log) => { s.setEncoding("hex"); await sleep(30); await read(s, log); }],
  ["pipe", async (s, log) => {
    await sleep(30);
    const to = new PassThrough();
    to.on("data", (d) => log("piped " + d));
    const ended = new Promise((done) => to.on("end", done));
    log("same " + (s.pipe(to) === to) + " paused " + s.isPaused());
    await ended;
  }],
];
for (const [name, use] of uses) {
  for (const accepted of [true, false]) {
    const log: string[] = [];
    const over = Promise.withResolvers<void>();
    const reader = (s: any) => { s.on("error", () => {}); s.pause(); use(s, (text) => log.push(text)).then(over.resolve, over.reject); };
    const writer = (s: any) => { s.on("error", () => {}); s.write("one"); setTimeout(() => s.end("two"), 70); };
    const server = net.createServer(accepted ? reader : writer);
    await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
    const client: any = net.connect((server.address() as any).port, "127.0.0.1", () => (accepted ? writer : reader)(client));
    await over.promise;
    console.log(name, accepted ? "accepted:" : "client:", log.join(" | "));
    client.destroy();
    server.close();
  }
}
