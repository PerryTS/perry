// fsync and fdatasync wait for the disk outside of the JS thread: the call
// returns first, other syncs can be in flight, and each callback runs once, in
// the async context of its call.
import * as fs from "node:fs";
import { AsyncLocalStorage } from "node:async_hooks";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_fsync_in_flight-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
const p = ROOT + "/file.txt";
const fd = fs.openSync(p, "w+");
const context = new AsyncLocalStorage<string>();
const seen: string[] = [];
let returned = false;

function done(name: string, args: unknown[]): void {
  seen.push(`${name} returned=${returned} args=${args.length} err=${args[0]} context=${context.getStore()}`);
  if (seen.length < 8) return;
  for (const line of seen.sort()) console.log(line);
  fs.closeSync(fd);
  console.log("content", fs.readFileSync(p, "utf8"));
}
for (let i = 0; i < 4; i++) {
  fs.writeSync(fd, `line ${i};`);
  context.run(`a${i}`, () => fs.fsync(fd, (...args) => done(`fsync ${i}`, args)));
  context.run(`b${i}`, () => fs.fdatasync(fd, (...args) => done(`fdatasync ${i}`, args)));
}
returned = true;
