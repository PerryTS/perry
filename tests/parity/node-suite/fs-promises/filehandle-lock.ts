// parity-node-argv: --experimental-stream-iter
// A writer, a started pull() and a web stream lock their FileHandle; the first two give it back however they end.
import * as fs from "node:fs";
import * as fsp from "node:fs/promises";
import { tmpdir } from "node:os";
const P = `${tmpdir()}/perry-filehandle-lock-${process.pid}.txt`;
fs.writeFileSync(P, "0123456789");
// Node ends the program when it collects a handle that nobody closed.
const handles: any[] = [];
const open = async (flags: string) => {
  const h: any = await fsp.open(P, flags);
  handles.push(h);
  return h;
};
const attempt = (f: () => any) => {
  try {
    f();
    return "ok";
  } catch (e: any) {
    return `${e.name} ${e.code} ${e.message}`;
  }
};
const free = (h: any) => attempt(() => h.writer().endSync());

const holders: [string, (h: any) => any][] = [
  ["writer", (h) => h.writer()],
  ["pull", (h) => h.pull({ chunkSize: 2 })[Symbol.asyncIterator]().next()],
  ["pullSync", (h) => h.pullSync({ chunkSize: 2 })[Symbol.iterator]().next()],
  ["web stream", (h) => h.readableWebStream()],
];
for (const [name, hold] of holders) {
  for (const method of ["writer", "pull", "pullSync", "readableWebStream"]) {
    const h = await open("r+");
    await hold(h);
    console.log(name, "->", method, attempt(() => h[method]()));
  }
  const h = await open("r+");
  await hold(h);
  const others = [
    (await h.read(Buffer.alloc(1), 0, 1, 0)).bytesRead,
    (await h.write("0", 0)).bytesWritten,
    (await h.stat()).size,
    attempt(() => h.createReadStream({ autoClose: false }).destroy()),
  ];
  console.log(name, "-> others", others.join());
}

const endings: [string, (h: any) => any][] = [
  ["end", (h) => h.writer().end()],
  ["endSync", (h) => h.writer().endSync()],
  ["fail", (h) => h.writer().fail(new Error("x"))],
  ["dispose", (h) => h.writer()[Symbol.dispose]()],
  ["asyncDispose", (h) => h.writer()[Symbol.asyncDispose]()],
  ["bad option", (h) => attempt(() => h.writer({ start: -5 }))],
  [
    "pull to the end",
    async (h) => {
      for await (const _ of h.pull());
    },
  ],
  [
    "pull that breaks",
    async (h) => {
      for await (const _ of h.pull({ chunkSize: 2 })) break;
    },
  ],
  [
    "pull that throws",
    async (h) => {
      try {
        for await (const _ of h.pull({ chunkSize: 2 })) throw new Error("x");
      } catch {}
    },
  ],
  [
    "pull that aborts",
    async (h) => {
      const abort = new AbortController();
      try {
        for await (const _ of h.pull({ chunkSize: 2, signal: abort.signal })) abort.abort();
      } catch (e: any) {
        console.log(e.name);
      }
    },
  ],
  [
    "pullSync that breaks",
    (h) => {
      for (const _ of h.pullSync({ chunkSize: 2 })) break;
    },
  ],
  ["pull that never starts", (h) => void h.pull()],
  ["web stream with a bad option", (h) => attempt(() => h.readableWebStream({ autoClose: 1 }))],
  ["web stream that is cancelled", (h) => h.readableWebStream().cancel()],
];
for (const [name, use] of endings) {
  const h = await open("r+");
  await use(h);
  console.log("after", name, free(h));
}
// A read that fails.
const unreadable = await open("a");
try {
  for await (const _ of unreadable.pull());
} catch (e: any) {
  console.log(e.code);
}
console.log("after a failed read", free(unreadable));
// A write that fails leaves the writer open.
const unwritable = await open("r");
const w = unwritable.writer();
console.log(await w.write("x").catch((e: any) => e.code), free(unwritable));
await w.end();
console.log("after its end", free(unwritable));
fs.unlinkSync(P);
process.exit(handles.length > 0 ? 0 : 1);
