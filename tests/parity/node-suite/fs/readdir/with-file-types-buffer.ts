import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_dirent_buffer-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
fs.mkdirSync(ROOT + "/dir");
fs.writeFileSync(ROOT + "/dir/inner.txt", "i");
fs.writeFileSync(ROOT + "/file.txt", "f");

function show(label: string, list: any[]): void {
  const names = list.map((e) => [
    Buffer.isBuffer(e.name),
    String(e.name),
    e.isFile(),
    Buffer.isBuffer(e.parentPath),
    String(e.parentPath).slice(ROOT.length),
  ]);
  names.sort((a, b) => (a[1] < b[1] ? -1 : a[1] > b[1] ? 1 : 0));
  console.log(label, JSON.stringify(names));
}

const opts = { withFileTypes: true, encoding: "buffer" } as any;
show("sync", fs.readdirSync(ROOT, opts) as any[]);
show("sync recursive", fs.readdirSync(ROOT, { ...opts, recursive: true }) as any[]);
show("sync utf8", fs.readdirSync(ROOT, { withFileTypes: true }) as any[]);
fs.readdir(ROOT, opts, (err: any, list: any) => {
  if (err) throw err;
  show("callback", list);
  fs.promises.readdir(ROOT, opts).then((l: any) => {
    show("promise", l);
    fs.rmSync(ROOT, { recursive: true, force: true });
  });
});
