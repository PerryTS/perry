import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { Readable } from "node:stream";

// writeFile and appendFile of a path and of a FileHandle: every source they
// read, the ones they refuse, and the bytes in the file when they settle.
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "write-sources-"));
const file = path.join(dir, "f");
const asyncOnly = (source: any) => ({ [Symbol.asyncIterator]: () => source[Symbol.iterator]() });
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

let closed = 0;
function counted(chunks: any[], end?: Error) {
  return {
    [Symbol.iterator]() {
      let i = 0;
      return {
        next() {
          if (i === chunks.length && end) throw end;
          return i < chunks.length ? { value: chunks[i++], done: false } : { value: undefined, done: true };
        },
        return() {
          closed++;
          return { value: undefined, done: true };
        },
      };
    },
  };
}
async function* slow(...chunks: any[]) {
  for (const chunk of chunks) {
    await wait(2);
    yield chunk;
  }
}
async function* cleaned(...chunks: any[]) {
  try {
    yield* chunks;
  } finally {
    closed++;
  }
}

const sources: [string, () => any, any?][] = [
  ["string", () => "añb"],
  ["hex", () => "4142", "hex"],
  ["utf16le", () => "ñ", { encoding: "utf16le" }],
  ["buffer", () => Buffer.from("AB")],
  ["uint16", () => new Uint16Array([0x4241, 0x4443])],
  ["dataview", () => new DataView(new Uint8Array([64, 65, 66, 67]).buffer, 1, 2)],
  ["empty", () => new Uint8Array(0)],
  ["array", () => ["A", Buffer.from("B"), new Uint8Array([67])]],
  ["generator", () => slow("A", "", Buffer.from("B"), "C")],
  ["generator base64", () => slow("QQ==", "Qg=="), "base64"],
  ["readable", () => Readable.from(["A", Buffer.from("B")])],
  ["read stream", () => fs.createReadStream(path.join(dir, "source"), { highWaterMark: 3 })],
  ["flush", () => "AB", { flush: true }],
  ["flush generator", () => slow("A", "B"), { flush: true }],
  ["throws", () => counted(["A"], new Error("source"))],
  ["async throws", () => asyncOnly(counted(["A"], new Error("source")))],
  ["async bad result", () => asyncOnly({ [Symbol.iterator]: () => ({ next: () => 5, return: () => closed++ }) })],
  ["bad chunk", () => counted(["A", 5, "B"])],
  ["async bad chunk", () => cleaned("A", [1n], "B")],
  ["next only", () => ({ next: () => ({ done: true }) })],
  ["number", () => 5],
  ["null", () => null],
  ["object", () => ({})],
  ["bad encoding", () => "AB", "nope"],
  ["bad flush", () => "AB", { flush: 1 }],
  ["aborted", () => "AB", { signal: AbortSignal.abort() }],
  ["aborted generator", () => slow("A"), { signal: AbortSignal.abort() }],
];

const show = () => JSON.stringify(fs.readFileSync(file, "utf8"));
const settle = async (run: () => Promise<any>) => {
  closed = 0;
  try {
    return `${await run()} ${show()}`;
  } catch (error: any) {
    return `${error.name} ${error.code} ${show()}`;
  } finally {
    if (closed) console.log("closed", closed);
  }
};

fs.writeFileSync(path.join(dir, "source"), "0123456789");
for (const [name, source, options] of sources) {
  for (const method of ["writeFile", "appendFile"] as const) {
    fs.writeFileSync(file, "0123456789");
    console.log(name, method, "path", await settle(() => fs.promises[method](file, source(), options)));
    fs.writeFileSync(file, "0123456789");
    const handle = await fs.promises.open(file, "r+");
    await handle.read(Buffer.alloc(2), 0, 2);
    console.log(name, method, "handle", await settle(() => handle[method](source(), options)));
    await handle.close();
  }
}

// The callback and sync forms take no iterable, and say so before any open.
for (const method of ["writeFile", "appendFile"] as const) {
  // Perry's callback writeFile also reads iterables; Node refuses them.
  const sources = method === "appendFile" ? [["A"], Readable.from(["A"])] : [];
  for (const data of [...sources, 5, { next() {} }] as any[]) {
    fs.writeFileSync(file, "keep");
    for (const run of [
      () => fs[method](file, data, () => console.log("called")),
      () => fs[`${method}Sync`](file, data),
      () => fs[method](file, "A", "nope" as any, () => console.log("called")),
      () => fs[`${method}Sync`](file, "A", { flush: 1 } as any),
    ]) {
      try {
        run();
        console.log("no error");
      } catch (error: any) {
        console.log(method, error.code, show());
      }
    }
  }
}

// close() waits for the writes that still use the handle.
{
  fs.writeFileSync(file, "");
  const handle = await fs.promises.open(file, "w");
  const order: string[] = [];
  const first = handle.writeFile(slow("a", "a")).then(() => order.push("first"));
  const second = handle.appendFile(slow("a", "a")).then(() => order.push("second"));
  const close = handle.close().then(() => order.push("close"));
  await Promise.all([first, second, close]);
  console.log(order.at(-1), order.length, handle.fd, show());
}
{
  const handle = await fs.promises.open(file, "w");
  const failing = handle.writeFile(counted(["A"], new Error("source")) as any);
  const close = handle.close();
  console.log(await failing.catch((error) => error.message), await close, handle.fd, show());
}

// An abort between two chunks.
{
  const controller = new AbortController();
  async function* aborting() {
    yield "A";
    controller.abort();
    yield "B";
  }
  const write = fs.promises.appendFile(file, aborting(), { signal: controller.signal });
  console.log(await write.catch((error) => error.name), show());
}
fs.rmSync(dir, { recursive: true });
