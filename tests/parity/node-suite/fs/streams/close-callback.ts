// close(cb) of a file stream calls cb once, also when the stream is closed, destroyed or failed already.
import * as fs from "node:fs";
import { tmpdir } from "node:os";
const P = `${tmpdir()}/perry-close-callback-${process.pid}.txt`;
const wait = (ms = 20) => new Promise((ok) => setTimeout(ok, ms));
fs.writeFileSync(P, "0123456789");

const makers: [string, () => any][] = [
  ["read", () => fs.createReadStream(P)],
  ["read kept", () => fs.createReadStream(P, { autoClose: false })],
  ["read missing", () => fs.createReadStream(P + ".none")],
  ["write", () => fs.createWriteStream(P + "w")],
  ["write kept", () => fs.createWriteStream(P + "w", { autoClose: false })],
  ["write missing", () => fs.createWriteStream(P + ".none/x")],
];
const before: [string, (s: any) => any][] = [
  ["new", () => {}],
  ["opened", () => wait()],
  ["destroyed", (s) => void s.destroy()],
  ["destroyed and closed", (s) => (s.destroy(), wait())],
  ["destroyed with an error", (s) => (s.destroy(new Error("given")), wait())],
  ["used up", (s) => (s.resume ? s.resume() : s.end("ab"), wait())],
  ["closed", (s) => (s.close(() => {}), wait())],
];
for (const [kind, make] of makers)
  for (const [name, prepare] of before) {
    const events: string[] = [];
    const stream = make();
    stream.on("error", (e: any) => events.push("error " + (e.code ?? e.message)));
    stream.on("close", () => events.push("close"));
    await prepare(stream);
    events.push("|");
    stream.close((...args: any[]) =>
      events.push("cb " + args.map((e) => e?.code ?? e?.message ?? String(e)).join()),
    );
    events.push("returned");
    await wait();
    console.log(kind, "-", name + ":", events.join(" "));
  }

const twice = fs.createReadStream(P);
const calls: string[] = [];
twice.close(() => calls.push("first"));
twice.close(() => calls.push("second"));
await wait();
twice.close(() => calls.push("third"));
twice.close();
await wait();
console.log(calls.join());
fs.unlinkSync(P);
fs.unlinkSync(P + "w");
