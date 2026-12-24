// The arguments of a call decide the `this` of its callback too: a descriptor, a
// signal or `flush` leaves it undefined, a symlink `type` makes it an object, and
// zero random bytes or an IPv6 address with a zone need no request (#17706).
import * as crypto from "node:crypto";
import * as dns from "node:dns";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-17706-"));
const file = path.join(dir, "file");
fs.writeFileSync(file, "abc");
const fd = fs.openSync(file, "r+");
const signal = new AbortController().signal;

const calls: [string, (callback: any) => void][] = [
  ["readFile path", (done) => fs.readFile(file, done)],
  ["readFile descriptor", (done) => fs.readFile(fd, done)],
  ["readFile descriptor, encoding", (done) => fs.readFile(fd, "utf8", done)],
  ["writeFile path", (done) => fs.writeFile(file, "x", { flush: false }, done)],
  ["writeFile descriptor", (done) => fs.writeFile(fd, "x", done)],
  ["writeFile descriptor error", (done) => fs.writeFile(99999, "x", done)],
  ["writeFile signal", (done) => fs.writeFile(file, "x", { signal }, done)],
  ["writeFile aborted", (done) => fs.writeFile(file, "x", { signal: AbortSignal.abort() }, done)],
  ["writeFile flush", (done) => fs.writeFile(file, "x", { flush: true }, done)],
  ["appendFile path", (done) => fs.appendFile(file, "x", "utf8", done)],
  ["appendFile descriptor", (done) => fs.appendFile(fd, "x", done)],
  ["appendFile flush", (done) => fs.appendFile(file, "x", { flush: true } as any, done)],
  ["symlink", (done) => fs.symlink(file, path.join(dir, "a"), done)],
  ["symlink type", (done) => fs.symlink(file, path.join(dir, "b"), "file", done)],
  ["symlink type error", (done) => fs.symlink(file, path.join(dir, "none", "b"), "file", done)],
  ["randomBytes", (done) => crypto.randomBytes(1, done)],
  ["randomBytes zero", (done) => crypto.randomBytes(0, done)],
  ["randomFill", (done) => crypto.randomFill(Buffer.alloc(4), 1, done)],
  ["randomFill empty", (done) => crypto.randomFill(Buffer.alloc(0), done)],
  ["randomFill from the end", (done) => crypto.randomFill(Buffer.alloc(4), 4, done)],
  ["randomFill size zero", (done) => crypto.randomFill(new Uint32Array(4), 1, 0, done)],
  ["lookup zone", (done) => dns.lookup("fe80::1%lo0", done)],
  ["lookup family that the address is not", (done) => dns.lookup("127.0.0.1", 6, done)],
];
for (const [name, call] of calls) {
  await new Promise<void>((resolve) => call(function (this: any, error: any) {
    console.log(name, this === undefined ? "undefined" : typeof this, error?.code ?? "ok");
    resolve();
  }));
}
fs.closeSync(fd);
fs.rmSync(dir, { recursive: true });
