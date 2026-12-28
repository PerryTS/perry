// parity-node-argv: --experimental-stream-iter
// A write with a position goes there, also in a file opened to append, and leaves the file position alone.
import * as fs from "node:fs";
import * as fsp from "node:fs/promises";
import { tmpdir } from "node:os";
const P = `${tmpdir()}/perry-positional-writes-${process.pid}.txt`;
const b = (s: string) => Buffer.from(s);
const done = (f: (cb: (e: any, n: any) => void) => void) =>
  new Promise((ok, no) => f((e, n) => (e ? no(e) : ok(n))));

const byFd: [string, (fd: number) => any][] = [
  ["writeSync buffer", (fd) => fs.writeSync(fd, b("xABx"), 1, 2, 2)],
  ["writeSync string", (fd) => fs.writeSync(fd, "AB", 2)],
  ["writevSync", (fd) => fs.writevSync(fd, [b("A"), b(""), b("B")], 2)],
  ["write buffer", (fd) => done((cb) => fs.write(fd, b("AB"), 0, 2, 2, cb))],
  ["write string", (fd) => done((cb) => fs.write(fd, "AB", 2, cb))],
  ["writev", (fd) => done((cb) => fs.writev(fd, [b("A"), b("B")], 2, cb))],
  ["behind the end", (fd) => fs.writeSync(fd, b("AB"), 0, 2, 12)],
  ["position null", (fd) => fs.writeSync(fd, b("AB"), 0, 2, null)],
];
const byHandle: [string, (h: any) => any][] = [
  ["handle.write buffer", async (h) => (await h.write(b("AB"), 0, 2, 2)).bytesWritten],
  ["handle.write string", async (h) => (await h.write("AB", 2)).bytesWritten],
  ["handle.writev", async (h) => (await h.writev([b("A"), b("B")], 2)).bytesWritten],
];
for (const how of ["write", "writev", "writeSync", "writevSync"])
  for (const options of [{ start: 2 }, {}])
    byHandle.push([
      `writer ${how} ${JSON.stringify(options)}`,
      async (h) => {
        const w = h.writer(options);
        const [one, two]: any[] = how.startsWith("writev") ? [["A", "B"], ["", "C"]] : ["AB", "C"];
        const results = [await w[how](one), await w[how](two)];
        return results.join() + (await w.end());
      },
    ]);

for (const flags of ["r+", "a", "a+"]) {
  for (const [name, write] of byFd) {
    fs.writeFileSync(P, "0123456789");
    const fd = fs.openSync(P, flags);
    if (flags !== "a") fs.readSync(fd, Buffer.alloc(5), 0, 5, null);
    const written = await write(fd);
    fs.writeSync(fd, "!");
    fs.closeSync(fd);
    console.log(flags, name, written, JSON.stringify(fs.readFileSync(P, "latin1")));
  }
  for (const [name, write] of byHandle) {
    fs.writeFileSync(P, "0123456789");
    const h = await fsp.open(P, flags);
    if (flags !== "a") await h.read(Buffer.alloc(5), 0, 5, null);
    const written = await write(h);
    await h.write("!");
    await h.close();
    console.log(flags, name, written, JSON.stringify(fs.readFileSync(P, "latin1")));
  }
  for (const chunks of [["AB"], ["A", "B", "C"]]) {
    fs.writeFileSync(P, "0123456789");
    const stream = fs.createWriteStream(P, { flags, start: 2 });
    stream.cork();
    for (const chunk of chunks) stream.write(chunk);
    stream.uncork();
    await new Promise((ok) => stream.end(ok));
    console.log(flags, "stream", chunks.join("+"), fs.readFileSync(P, "latin1"));
  }
}

// One write call takes less than 2 GiB, so a run of writes has to go on where it stopped.
const big = Buffer.alloc(3 << 20, "z");
fs.writeFileSync(P, "0123456789");
const h: any = await fsp.open(P, "r+");
const w = h.writer({ start: 5 });
await Promise.all([w.write(big), w.writev([big, "end"])]);
console.log(await w.end(), fs.statSync(P).size, fs.readFileSync(P, "latin1").slice(0, 7));
await h.close();
fs.unlinkSync(P);
