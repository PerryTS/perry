// Duplex.from() writes to an fs.WriteStream through its public methods.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { Duplex, Readable } from "node:stream";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "duplex-from-"));
const file = path.join(dir, "out.txt");
const settled = (duplex: Duplex, name: string) =>
  new Promise<void>((resolve) => {
    duplex.on("error", (error: any) => { console.log(name, "error", error.code); resolve(); });
    duplex.on("finish", () => { console.log(name, "finish", fs.readFileSync(file, "utf8")); resolve(); });
  });

const pair = Duplex.from({ writable: fs.createWriteStream(file) } as any);
let done = settled(pair, "pair");
pair.write("hello ");
pair.end("world");
await done;

const both = Duplex.from({ writable: fs.createWriteStream(file), readable: Readable.from(["r"]) } as any);
done = settled(both, "both");
const read: string[] = [];
both.on("data", (chunk) => read.push(String(chunk)));
const ended = new Promise((resolve) => both.on("end", resolve));
both.end("w");
await done;
await ended;
console.log(read);

const slow = Duplex.from({ writable: fs.createWriteStream(file, { highWaterMark: 4 }) } as any);
done = settled(slow, "slow");
for (let i = 0; i < 12; i++) slow.write(`chunk${i},`);
slow.end();
await done;

const direct = Duplex.from(fs.createWriteStream(file) as any);
done = settled(direct, "direct");
direct.end("direct");
await done;
console.log(direct.readable, direct.writable);

const missing = Duplex.from({ writable: fs.createWriteStream(path.join(dir, "no", "file")) } as any);
done = settled(missing, "missing");
missing.write("q");
await done;

const sink = fs.createWriteStream(file);
const dropped = Duplex.from({ writable: sink } as any);
dropped.on("error", () => {});
sink.on("error", () => {});
sink.on("close", () => { console.log("sink closed", sink.destroyed); fs.rmSync(dir, { recursive: true }); });
sink.on("open", () => dropped.destroy());
