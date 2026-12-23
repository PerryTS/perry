import { createReadStream } from "node:fs";
import { fileURLToPath } from "node:url";
import { Duplex, PassThrough, Readable } from "node:stream";
// read() answers { done, value } in this order, for a chunk, the end and data
// that comes later.
const later = new PassThrough();
setTimeout(() => later.end("late"), 5);
const pair = new PassThrough();
setTimeout(() => pair.end("pair"), 5);
const file = createReadStream(fileURLToPath(import.meta.url), { encoding: "utf8", start: 0, end: 5 });
const sources: Record<string, any> = {
  ready: (Readable as any).toWeb(Readable.from(["x"])),
  later: (Readable as any).toWeb(later),
  duplex: (Duplex as any).toWeb(pair).readable,
  file: (Readable as any).toWeb(file),
};
for (const [name, web] of Object.entries(sources)) {
  const reader = web.getReader();
  for (let end = false; !end; ) {
    const result = await reader.read();
    end = result.done;
    console.log(name, Object.keys(result).join(), end || String(result.value).length > 0);
  }
}
