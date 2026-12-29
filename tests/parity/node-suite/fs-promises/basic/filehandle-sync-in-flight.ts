// A FileHandle that is closed while syncs are in flight closes after them.
import * as fsp from "node:fs/promises";
import { AsyncLocalStorage } from "node:async_hooks";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = mkdtempSync(join(tmpdir(), "perry_node_suite_fs_promises_sync_in_flight-"));
process.on("exit", () => rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";
const context = new AsyncLocalStorage<string>();
const order: string[] = [];

const fh = await fsp.open(p, "w+");
await fh.writeFile("hello");
const all = [
  context.run("one", () => fh.sync().then((v) => { order.push(`sync ${v} ${context.getStore()}`); })),
  context.run("two", () => fh.datasync().then((v) => { order.push(`sync ${v} ${context.getStore()}`); })),
  fh.close().then((v) => { order.push(`close ${v}`); }),
];
order.push("called");
await Promise.all(all);
console.log(order[0]);
console.log(order.slice(1, 3).sort().join(", "));
console.log(order[3]);
console.log("fd after close", fh.fd);
for (const name of ["sync", "datasync"] as const) {
  try {
    await fh[name]();
    console.log(name, "no error");
  } catch (err) {
    console.log(name, (err as NodeJS.ErrnoException).code, (err as NodeJS.ErrnoException).syscall);
  }
}
console.log("content", await fsp.readFile(p, "utf8"));
