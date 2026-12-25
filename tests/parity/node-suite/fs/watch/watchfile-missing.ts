// fs.watchFile on a missing file calls its listener once, soon, with two empty Stats.
import { AsyncLocalStorage, createHook } from "node:async_hooks";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-watchfile-"));
const missing = (name: string) => path.join(dir, name);
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const show = (s: any) => [s.size, s.mtimeMs, s.nlink, s.mode, s.ino, s.uid, s.gid, s.isFile()].map(String).join(" ");

const order: string[] = [];
fs.watchFile(missing("long"), { interval: 60_000 }, (curr, prev) => { order.push("listener"); console.log("missing:", show(curr), "|", show(prev)); });
order.push("returned");
process.nextTick(() => order.push("nextTick"));
await Promise.resolve();
order.push("microtask");
await sleep(300);
console.log("order:", order.join(","));
fs.unwatchFile(missing("long"));

let count = 0;
fs.watchFile(missing("short"), { interval: 20 }, () => count++);
await sleep(300);
console.log("calls while missing:", count);
const changed = new Promise<string>((resolve) => fs.watchFile(missing("short"), (curr, prev) => resolve(curr.size + " " + prev.size)));
fs.writeFileSync(missing("short"), "abc");
console.log("created:", await changed, count);
const gone = new Promise<string>((resolve) => fs.watchFile(missing("short"), (curr, prev) => { if (curr.nlink === 0) resolve(curr.size + " " + prev.size); }));
fs.rmSync(missing("short"));
console.log("deleted:", await gone);
fs.unwatchFile(missing("short"));

let two = "";
fs.watchFile(missing("two"), { interval: 60_000 }, () => { two += "a"; });
const watcher = fs.watchFile(missing("two"), () => { two += "b"; });
watcher.on("change", function (this: any) { two += this === watcher ? "c" : "?"; });
await sleep(200);
fs.watchFile(missing("two"), () => { two += "d"; });
await sleep(200);
console.log("listeners:", two);
fs.unwatchFile(missing("two"));

let stopped = 0;
fs.watchFile(missing("stopped"), { interval: 20 }, () => stopped++);
fs.unwatchFile(missing("stopped"));
await sleep(150);
console.log("stopped first:", stopped);

fs.watchFile(missing("big"), { bigint: true, interval: 60_000 }, (curr, prev) => console.log("bigint:", typeof curr.size, curr.size === 0n, prev.mtimeNs === 0n));
await sleep(200);
fs.unwatchFile(missing("big"));

// Every listener gets the Stats, also when an earlier one makes the collector run.
const seen: any[] = [];
const collecting = (curr: any, prev: any) => {
  for (let i = 0, kept: any[] = []; i < 200_000; i++) kept[i % 100] = { i };
  seen.push([curr.size, prev.size]);
};
for (let i = 0; i < 4; i++) fs.watchFile(missing("many"), { interval: 60_000 }, (curr, prev) => collecting(curr, prev));
await sleep(200);
console.log("every listener:", JSON.stringify(seen));
fs.unwatchFile(missing("many"));

// The watcher is the one STATWATCHER resource, and its listener runs in the context of the call.
let resources = 0;
const hook = createHook({ init(_id, type) { if (type === "STATWATCHER") resources++; } }).enable();
const storage = new AsyncLocalStorage<string>();
storage.run("caller", () => fs.watchFile(missing("hook"), { interval: 60_000 }, () => console.log("context:", storage.getStore())));
await sleep(200);
hook.disable();
console.log("resources:", resources);
fs.unwatchFile(missing("hook"));

fs.writeFileSync(missing("present"), "x");
let present = 0;
fs.watchFile(missing("present"), { interval: 20 }, () => present++);
await sleep(200);
console.log("present file:", present);
fs.unwatchFile(missing("present"));
fs.rmSync(dir, { recursive: true });
// The first result alone does not keep the process, but it is delivered.
fs.watchFile(missing("weak"), { persistent: false, interval: 20 }, () => console.log("not persistent"));
