// parity-gc: stress
// The mode that `new fs.Utf8Stream({ mode })` got is passed to `open` on every
// reopen. The program replaces the stream's own `mode` meanwhile, so that only
// the stream's state still knows the value.
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-utf8-mode-"));
const first = path.join(dir, "first.log");
const seen: string[] = [];

function makeMode(tag: string) {
  return { name: ["mode", "of", "the", "stream", tag].join("-"), list: [tag, tag + tag] };
}

const customFs = {
  open(file: string, flags: string, mode: any, cb: (err: Error | null, fd?: number) => void) {
    const m = mode;
    seen.push(path.basename(file) + " " + flags + " " + typeof m + " " + JSON.stringify(m));
    fs.open(file, flags, 0o644, cb);
  },
};

function makeStream() {
  return new (fs as any).Utf8Stream({ dest: first, sync: false, mode: makeMode("a"), fs: customFs });
}
const stream = makeStream();

function churn() {
  const keep: string[] = [];
  for (let i = 0; i < 2000; i++) keep.push(["filler", i, "text", i * 3].join("/"));
  return keep.length;
}

let opened = 0;
stream.on("ready", () => {
  if (++opened === 2) {
    stream.write("after\n");
    stream.end();
    return;
  }
  delete stream.mode;
  Object.defineProperty(stream, "mode", { get: () => 0, set: () => {} });
  setTimeout(() => {
    churn();
    const g = (globalThis as any).gc;
    if (typeof g === "function") g();
    churn();
    setTimeout(() => stream.reopen(path.join(dir, "second.log")), 1);
  }, 1);
});
stream.on("close", () => {
  for (const line of seen) console.log(line);
  console.log(fs.readFileSync(path.join(dir, "second.log"), "utf8").trim());
  fs.rmSync(dir, { recursive: true, force: true });
});
