// mock.timers replaces the timer functions a program calls. The callbacks of
// the built-in modules do not wait for a tick(), and `this` in them is the same
// as without a mock.
import { mock } from "node:test";
import * as childProcess from "node:child_process";
import * as crypto from "node:crypto";
import * as dns from "node:dns";
import * as fs from "node:fs";
import * as http from "node:http";
import * as os from "node:os";
import * as path from "node:path";
import { PassThrough, Readable, Writable, finished, pipeline } from "node:stream";
import * as zlib from "node:zlib";

const root = fs.mkdtempSync(path.join(os.tmpdir(), "perry-mock-builtin-"));
const file = path.join(root, "file");
fs.writeFileSync(file, "text");

const guard = setTimeout(() => {
  console.log("still waiting for:", [...waiting].sort().join(", "));
  process.exit(1);
}, 20_000);
const waiting = new Set<string>();
let seen: string[] = [];
let settled = () => {};

function done(name: string, text: string) {
  if (!waiting.delete(name)) return;
  seen.push(name + ": " + text);
  if (waiting.size === 0) settled();
}
// A callback that prints its `this`.
function callback(name: string): any {
  waiting.add(name);
  return function (this: unknown) {
    done(name, "this " + typeof this);
  };
}
// An event or a promise.
function event(name: string): () => void {
  waiting.add(name);
  return () => done(name, "seen");
}

function start() {
  fs.access(file, callback("fs.access"));
  fs.stat(file, callback("fs.stat"));
  fs.exists(file, callback("fs.exists"));
  fs.readdir(root, callback("fs.readdir"));
  fs.readFile(file, callback("fs.readFile"));
  fs.writeFile(path.join(root, "written"), "text", callback("fs.writeFile"));
  fs.promises.stat(file).then(event("fs.promises.stat"));
  fs.createReadStream(file).on("close", event("fs.createReadStream")).resume();
  crypto.randomBytes(8, callback("crypto.randomBytes"));
  crypto.randomInt(8, callback("crypto.randomInt"));
  crypto.pbkdf2("password", "salt", 1, 8, "sha256", callback("crypto.pbkdf2"));
  crypto.scrypt("password", "salt", 8, callback("crypto.scrypt"));
  crypto.subtle.digest("SHA-256", new Uint8Array(1)).then(event("crypto.subtle.digest"));
  zlib.gzip("text", callback("zlib.gzip"));
  dns.lookup("127.0.0.1", callback("dns.lookup"));
  childProcess.exec("exit 0", callback("child_process.exec"));
  childProcess.spawn(path.join(root, "missing")).on("error", event("child_process.spawn"));
  const through = new PassThrough();
  finished(through, event("stream.finished"));
  through.resume().end("text");
  const sink = new Writable({ write: (_chunk, _encoding, next) => next() });
  pipeline(Readable.from(["text"]), sink, callback("stream.pipeline"));
  const ended = event("http.get");
  const server = http.createServer((_request, response) => response.end("text"));
  server.listen(0, "127.0.0.1", () => {
    const { port } = server.address() as any;
    http.get({ host: "127.0.0.1", port, agent: false }, (response) => {
      response.resume().on("end", () => server.close(ended));
    });
  });
}

for (const api of ["setImmediate", "setTimeout", "setInterval", "Date"] as const) {
  seen = [];
  let own = 0;
  mock.timers.enable({ apis: [api] });
  if (api === "setImmediate") setImmediate(() => own++);
  if (api === "setTimeout") setTimeout(() => own++, 1);
  if (api === "setInterval") setInterval(() => own++, 1);
  const all = new Promise<void>((resolve) => (settled = resolve));
  start();
  await all;
  console.log(api + ": the program's own before tick():", own);
  mock.timers.tick(1);
  console.log("after:", own);
  console.log(seen.sort().join("\n"));
  mock.timers.reset();
}
clearTimeout(guard);
fs.rmSync(root, { recursive: true });
