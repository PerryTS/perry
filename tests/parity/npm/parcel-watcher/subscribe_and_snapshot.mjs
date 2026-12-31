// The npm original with its own addon: events, ignored files, snapshots, and many
// subscriptions one after another.
import watcher from "@parcel/watcher";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const top = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "w-"))),
  d = path.join(top, "año nuevo");
fs.mkdirSync(path.join(d, "skip"), { recursive: true });
const seen = new Map();
const s = await watcher.subscribe(
  d,
  (e, ev) => {
    if (e) throw e;
    for (const x of ev) seen.set(path.relative(d, x.path), x.type);
  },
  { ignore: ["skip", "**/*.log"] },
);
const see = async (f, t) => {
  for (let i = 0; i < 100 && seen.get(f) !== t; i++) await wait(50);
  console.log(f, seen.get(f));
};
fs.writeFileSync(path.join(d, "ñ 1.txt"), "1");
await see("ñ 1.txt", "create");
fs.writeFileSync(path.join(d, "ñ 1.txt"), "22");
await see("ñ 1.txt", "update");
fs.mkdirSync(path.join(d, "sub"));
await see("sub", "create");
fs.writeFileSync(path.join(d, "sub", "b"), "1");
await see("sub/b", "create");
fs.renameSync(path.join(d, "ñ 1.txt"), path.join(d, "z"));
await see("ñ 1.txt", "delete");
await see("z", "create");
fs.writeFileSync(path.join(d, "skip", "x"), "1");
fs.writeFileSync(path.join(d, "x.log"), "1");
fs.unlinkSync(path.join(d, "z"));
await see("z", "delete");
console.log(seen.has("x.log"), seen.has("skip/x"));
await s.unsubscribe();
seen.clear();
fs.writeFileSync(path.join(d, "late"), "1");
await wait(300);
console.log("after unsubscribe", seen.size);
try {
  await watcher.subscribe(path.join(d, "none"), () => {});
  console.log("no error");
} catch (e) {
  console.log(e.name, e.message.replace(top, ""));
}
const snap = path.join(top, "é.snap");
await watcher.writeSnapshot(d, snap);
await wait(50);
fs.unlinkSync(path.join(d, "late"));
fs.writeFileSync(path.join(d, "n"), "1");
// The system reports a change some time after it.
let since = [];
for (let i = 0; i < 100 && since.length < 2; i++) {
  await wait(50);
  since = await watcher.getEventsSince(d, snap);
}
console.log(since.map((e) => e.type + " " + path.relative(d, e.path)).sort());
for (let i = 0; i < 100; i++) {
  const q = await watcher.subscribe(d, () => {});
  await q.unsubscribe();
}
console.log("100");
fs.rmSync(top, { recursive: true });
console.log(fs.existsSync(top));
