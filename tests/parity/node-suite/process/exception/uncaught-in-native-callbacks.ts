// An error thrown by a callback the runtime calls for an I/O event is an
// uncaught exception: the 'uncaughtException' listener gets it, the listeners
// after it are not called, and the program goes on.
import dgram from "node:dgram";
import http from "node:http";
import { spawnSync } from "node:child_process";
import { Worker } from "node:worker_threads";

const marker = "__uncaught_in_native_callbacks_child__";
const at = process.argv.indexOf(marker);
const role = at < 0 ? "" : process.argv[at + 1];
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

const server = http.createServer((req, res) => {
  if (req.url === "/slow") return void setTimeout(() => res.end("slow"), 100);
  req.resume();
  req.on("end", () => res.end("ok"));
});

if (role) {
  // What an error leaves behind when nothing takes it.
  if (role === "monitor") process.on("uncaughtExceptionMonitor", () => {});
  if (role === "listener throws") process.on("uncaughtException", () => { throw new Error("again"); });
  process.on("exit", (code) => console.log("exit", code));
  server.listen(0, "127.0.0.1", () => {
    http.get({ port: (server.address() as any).port, host: "127.0.0.1" }, () => { throw new Error("boom"); });
  });
} else {
  let seen: string[] = [];
  process.on("uncaughtException", (error: any) => seen.push(error.message));
  const boom = (text: string) => () => { throw new Error(text); };
  const report = (name: string) => { console.log(name, JSON.stringify(seen)); seen = []; };

  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const port = (server.address() as any).port;
  const request = (path = "/", method = "GET", extra: any = {}) =>
    http.request({ port, host: "127.0.0.1", path, method, agent: false, ...extra });
  const settle = async (name: string, start: (note: (text: string) => void) => any, path = "/", method = "GET", extra = {}) => {
    const r = request(path, method, extra);
    r.on("error", () => {});
    start.call(null, (text) => seen.push(text), r as any);
    r.end();
    await wait(60);
    report(name);
  };
  const cases: Record<string, (note: (text: string) => void, r: http.ClientRequest) => void> = {
    "request socket": (note, r) => { r.on("socket", boom("socket")); r.on("socket", () => note("second")); r.on("response", (x) => x.resume()); },
    "request finish": (note, r) => { r.on("finish", boom("finish")); r.on("finish", () => note("second")); r.on("response", (x) => x.resume()); },
    "response data": (note, r) => { r.on("response", (x) => { x.on("data", boom("data")); x.on("data", () => note("second")); x.on("end", () => note("end")); }); },
    "response end": (note, r) => { r.on("response", (x) => { x.resume(); x.on("end", boom("end")); x.on("end", () => note("second")); }); },
    "response close": (note, r) => { r.on("response", (x) => { x.resume(); x.on("close", boom("close")); x.on("close", () => note("second")); }); },
  };
  for (const [name, start] of Object.entries(cases)) await settle(name, start as any);

  // The callbacks of write() and end(), and events that need a request of
  // their own.
  {
    const r = request("/", "POST").on("response", (x) => x.resume());
    r.write("a", boom("write"));
    r.end();
    await wait(60);
    report("write callback");
    request("/", "POST").on("response", (x) => x.resume()).end("b", boom("end"));
    await wait(60);
    report("end callback");
  }
  {
    const r = http.request({ port, host: "127.0.0.1", agent: false }, boom("response callback"));
    r.on("response", () => seen.push("second"));
    r.end();
    await wait(60);
    report("response callback");
    r.destroy();
  }
  {
    const r = request("/slow", "GET", { timeout: 20 }).on("response", (x) => x.resume());
    r.on("timeout", boom("timeout"));
    r.end();
    await wait(200);
    report("request timeout");
  }
  {
    const r = request("/").on("response", (x) => x.resume());
    r.on("close", boom("close"));
    r.end();
    await wait(60);
    report("request close");
  }
  {
    const r = http.request({ port: 1, host: "127.0.0.1", agent: false });
    r.on("error", boom("error"));
    r.on("close", () => seen.push("closed"));
    r.end();
    await wait(60);
    report("request error");
  }
  console.log("next request", await new Promise((done) => request("/").on("response", (x) => { x.resume(); done(x.statusCode); }).end()));

  {
    const socket = dgram.createSocket("udp4");
    let count = 0;
    socket.on("message", (message) => { count++; throw new Error("message " + message); });
    socket.bind(0, "127.0.0.1", boom("bind"));
    await wait(30);
    report("dgram bind");
    const sender = dgram.createSocket("udp4");
    for (const text of ["a", "b", "c"]) sender.send(text, socket.address().port, "127.0.0.1");
    await wait(60);
    seen.sort();
    report("dgram messages " + count);
    sender.close();
    socket.close(boom("close callback"));
    await wait(30);
    report("dgram close");
    // The callback is the event's last listener.
    const throwing = dgram.createSocket("udp4");
    throwing.on("listening", boom("listening"));
    throwing.on("close", boom("close"));
    throwing.bind(0, "127.0.0.1", () => seen.push("bind callback"));
    await wait(30);
    throwing.close(() => seen.push("close callback"));
    await wait(30);
    report("dgram callbacks behind a throw");
  }
  {
    const worker = new Worker("const { parentPort } = require('node:worker_threads'); for (const n of [1, 2, 3]) parentPort.postMessage(n);", { eval: true });
    worker.on("message", (n) => { throw new Error("message " + n); });
    const exited = new Promise((done) => worker.on("exit", done));
    worker.on("exit", boom("exit"));
    await exited;
    await wait(30);
    report("Worker");
  }
  {
    // A `once` listener that a throw kept from running waits for the next event.
    const worker = new Worker("const { parentPort } = require('node:worker_threads'); for (const n of [1, 2, 3]) parentPort.postMessage(n);", { eval: true });
    let thrown = false;
    worker.on("message", () => { if (!thrown) { thrown = true; throw new Error("first"); } });
    worker.once("message", (n) => seen.push("once " + n));
    await new Promise((done) => worker.on("exit", done));
    await wait(30);
    report("Worker once behind a throw");
  }
  if (process.platform !== "win32") {
    process.on("SIGUSR2", boom("signal"));
    process.kill(process.pid, "SIGUSR2");
    await wait(60);
    report("signal");
    process.removeAllListeners("SIGUSR2");
    let thrown = false;
    process.on("SIGUSR2", () => { if (!thrown) { thrown = true; throw new Error("first"); } });
    process.once("SIGUSR2", () => seen.push("once"));
    for (let i = 0; i < 3; i++) { process.kill(process.pid, "SIGUSR2"); await wait(60); }
    report("signal once behind a throw, left " + process.listenerCount("SIGUSR2"));
  }
  server.close();

  const script = process.argv[1];
  const self = typeof script === "string" && script.endsWith(".ts") ? [script] : [];
  for (const name of ["no listener", "monitor", "listener throws"]) {
    const child = spawnSync(process.execPath, [...self, marker, name], { encoding: "utf8", timeout: 10000 });
    console.log(name, child.status, JSON.stringify(child.stdout), /Error: (boom|again)/.exec(child.stderr)?.[0]);
  }
  process.once("beforeExit", boom("beforeExit"));
  // Emitted again after a handled error.
  process.on("beforeExit", () => seen.push("again"));
  process.on("exit", (code) => report("exit " + code));
}
