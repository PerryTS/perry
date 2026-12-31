// What a program sees of a request after its answer, step by step.
import { createServer, get, IncomingMessage } from "node:http";
import type { AddressInfo } from "node:net";

const log: string[] = [];
const seen = (r: any) => [r.complete, r.readableEnded, r.destroyed, r.closed, r.aborted, r.errored].map(v => v === null ? "-" : v ? 1 : 0).join("");
const nextTick = () => new Promise<void>(resolve => process.nextTick(resolve));

type Way = (req: IncomingMessage, note: (what: string) => void) => void;
const ways: Record<string, Way> = {
  untouched() {},
  close: (req, note) => { req.on("close", () => note("close " + seen(req))); },
  all: (req, note) => {
    for (const name of ["end", "close", "error", "aborted"]) req.on(name, () => note(name + " " + seen(req)));
  },
  late: (req, note) => {
    req.on("end", () => process.nextTick(() => req.on("close", () => note("late close " + seen(req)))));
  },
  ownDestroy: (req, note) => {
    (req as any)._destroy = function (err: any, cb: any) { note("_destroy " + err); cb(); };
    req.on("close", () => note("close"));
  },
  ownDestroyError: (req, note) => {
    (req as any)._destroy = function (_err: any, cb: any) { cb(new Error("own")); };
    req.on("error", e => note("error " + e.message));
    req.on("close", () => note("close"));
  },
  countChangedAtEnd: (req, note) => {
    req.on("end", () => {
      const count = req.listenerCount;
      (req as any).listenerCount = function (name: string) { note("count " + name); return count.call(this, name); };
    });
    req.on("close", () => note("close"));
  },
  destroyedAtEnd: (req, note) => {
    req.on("end", () => { req.destroy(); note("destroyed " + seen(req)); });
    req.on("error", e => note("error " + e.message));
    req.on("close", () => note("close " + seen(req)));
  },
};

let way = "";
let settled: () => void;
const server = createServer((req, res) => {
  const note = (what: string) => log.push(what);
  ways[way](req, note);
  res.on("finish", async () => {
    const steps: string[] = [];
    for (let i = 0; i < 8; i++) { steps.push(seen(req)); await nextTick(); }
    await new Promise(resolve => setImmediate(resolve));
    steps.push(seen(req));
    // How many ticks a step takes is not compared, only the order of states.
    log.push("states " + steps.filter((s, i) => s !== steps[i - 1]).join(" "));
    settled();
  });
  res.end("ok");
});
server.listen(0, "127.0.0.1", async () => {
  const { port } = server.address() as AddressInfo;
  for (way of Object.keys(ways)) {
    log.length = 0;
    const done = new Promise<void>(resolve => { settled = resolve; });
    await new Promise<void>(resolve => get({ port, host: "127.0.0.1", agent: false }, r => { r.resume(); r.on("end", resolve); }));
    await done;
    console.log(way + ": " + log.join(" | "));
  }
  server.close();
});
