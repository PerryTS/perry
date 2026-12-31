import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// statfs describes the volume that holds the path, whatever the path names on
// it. Only relations are printed: sizes and free space belong to the machine.
const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_statfs_volume-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));

const file = join(ROOT, "file.txt");
fs.writeFileSync(file, "x");
const named = join(ROOT, "資料 é");
fs.mkdirSync(named);
// Longer than MAX_PATH of Windows.
const long = join(ROOT, ...Array.from({ length: 6 }, (_, i) => String(i).repeat(50)));
fs.mkdirSync(long, { recursive: true });

const whole = fs.statfsSync(ROOT);

function show(label: string, st: any) {
  const n = (key: string) => Number(st[key]);
  console.log(label, {
    keys: Object.keys(st).join(),
    kind: typeof st.blocks,
    blockIsPowerOfTwo: n("bsize") > 0 && Number.isInteger(Math.log2(n("bsize"))),
    overOneMiB: n("frsize") * n("blocks") > 1024 * 1024,
    free: n("bfree") > 0 && n("bfree") <= n("blocks"),
    available: n("bavail") > 0 && n("bavail") <= n("bfree"),
    sameVolume: n("bsize") === whole.bsize && n("blocks") === whole.blocks,
    noTypeOrFilesOnWindows:
      process.platform !== "win32" || (n("type") === 0 && n("files") === 0 && n("ffree") === 0),
  });
}

function showError(label: string, path: string, err: any) {
  console.log(label, err.name, err.code, err.errno, err.syscall, err.path === path);
  console.log(label, err.message === `ENOENT: no such file or directory, statfs '${path}'`);
}

show("directory", whole);
show("bigint", fs.statfsSync(ROOT, { bigint: true }));
show("file", fs.statfsSync(file));
show("non-ASCII", fs.statfsSync(named));
show("long", fs.statfsSync(long));

// Argument errors leave the callback form at once.
const never = () => console.log("not called");
for (const [label, call] of [
  ["path", () => fs.statfs(1 as any, never)],
  ["option", () => fs.statfs(file, { get bigint(): boolean { throw new RangeError("getter"); } }, never)],
] as const) {
  try {
    call();
    console.log(label, "no error");
  } catch (err: any) {
    console.log(label, err.name, err.code, err.message);
  }
}

const missing = join(ROOT, "missing", "deeper");
try {
  fs.statfsSync(missing);
  console.log("no error");
} catch (err) {
  showError("sync", missing, err);
}

fs.statfs(file, (err, st) => {
  console.log("callback error:", err);
  show("callback", st);
  fs.statfs(missing, async (err) => {
    showError("callback", missing, err);
    show("promise", await fs.promises.statfs(file));
    show("promise bigint", await fs.promises.statfs(file, { bigint: true }));
    await fs.promises.statfs(missing).then(
      () => console.log("no error"),
      (err) => showError("promise", missing, err),
    );
  });
});
