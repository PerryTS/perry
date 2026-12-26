// A callable Proxy in the place of the encoding, or behind it, is the callback
// of write() and end() on every kind of Writable. One that cannot be called is
// an unknown encoding.
import { spawn } from "node:child_process";
import * as fs from "node:fs";
import * as net from "node:net";
import * as os from "node:os";
import * as path from "node:path";
import { Writable } from "node:stream";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "proxy-callback-"));
let log: string[] = [];
let settle = () => {};
const called = (what: string) => {
  log.push(what);
  settle();
};
process.on("uncaughtException", (error: any) => called(`uncaught ${error.name}`));

const callbacks: Record<string, any> = {
  arrow: new Proxy((error: any) => called(`called ${error ?? "ok"}`), {}),
  bound: new Proxy(
    function (this: any) {
      called(`called with ${this.name}`);
    }.bind({ name: "this" }),
    {},
  ),
  nested: new Proxy(new Proxy(() => called("called nested"), {}), {}),
  trap: new Proxy(() => {}, { apply: () => called("trapped") }),
};
// A call of it throws, which only the uncaughtException handler hears.
const classProxy = new Proxy(class {}, {}) as any;
const notCallable = new Proxy({}, {}) as any;

// Calls the method and waits for the callback.
const run = async (name: string, stream: any, op: string, args: any[]) => {
  log = [];
  const settled = new Promise<void>((ok) => (settle = ok));
  try {
    stream[op](...args);
    await settled;
  } catch (error: any) {
    log.push(`threw ${error.code}`);
  }
  console.log(name, op, log.join());
};

const sinks: Record<string, () => Promise<{ stream: any; text: () => Promise<string> }>> = {
  async Writable() {
    let got = "";
    const stream = new Writable({
      write(chunk, _encoding, done) {
        got += chunk;
        done();
      },
    });
    return { stream, text: async () => got };
  },
  async file() {
    const file = path.join(dir, "file");
    const stream = fs.createWriteStream(file);
    const closed = new Promise((ok) => stream.on("close", ok));
    return { stream, text: () => closed.then(() => fs.readFileSync(file, "utf8")) };
  },
  async socket() {
    let got = "";
    const server = net.createServer((peer) => {
      peer.on("data", (chunk) => (got += chunk));
      peer.on("end", () => peer.end());
    });
    await new Promise<void>((ok) => server.listen(0, "127.0.0.1", ok));
    const stream = net.connect((server.address() as any).port, "127.0.0.1");
    await new Promise((ok) => stream.on("connect", ok));
    stream.resume();
    const closed = new Promise((ok) => stream.on("close", () => server.close(ok)));
    return { stream, text: () => closed.then(() => got) };
  },
  async child() {
    let got = "";
    const child = spawn("cat");
    child.stdout.on("data", (chunk) => (got += chunk));
    const closed = new Promise((ok) => child.on("close", ok));
    return { stream: child.stdin, text: () => closed.then(() => got) };
  },
};

for (const [kind, open] of Object.entries(sinks)) {
  for (const [name, callback] of Object.entries(callbacks)) {
    const { stream, text } = await open();
    await run(`${kind} ${name}`, stream, "write", ["a", callback]);
    await run(`${kind} ${name} after an encoding`, stream, "write", ["Yg==", "base64", callback]);
    await run(`${kind} ${name}`, stream, "end", ["c", callback]);
    console.log(kind, name, await text());
  }
  {
    const { stream } = await open();
    await run(`${kind} class`, stream, "write", ["a", classProxy]);
    stream.destroy();
  }
  const { stream, text } = await open();
  await run(`${kind} not callable`, stream, "write", ["a", notCallable]);
  await run(`${kind} not callable`, stream, "end", ["a", notCallable]);
  await run(`${kind} only a callback`, stream, "end", [callbacks.arrow]);
  console.log(kind, `[${await text()}]`);
}
for (const [name, callback] of Object.entries(callbacks)) {
  await run(`stdout ${name}`, process.stdout, "write", ["out\n", callback]);
}
await run("stdout class", process.stdout, "write", ["out\n", classProxy]);
await run("stdout not callable", process.stdout, "write", ["out\n", notCallable]);
fs.rmSync(dir, { recursive: true });
