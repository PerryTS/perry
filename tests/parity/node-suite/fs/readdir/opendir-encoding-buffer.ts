import * as fs from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_opendir_buffer-"));
process.on("exit", () => fs.rmSync(ROOT, { recursive: true, force: true }));
fs.writeFileSync(ROOT + "/a.txt", "a");

function show(label: string, dir: any): void {
  const e = dir.readSync();
  console.log(label, Buffer.isBuffer(e.name), String(e.name), typeof e.parentPath, typeof dir.path);
  dir.closeSync();
}

show("sync buffer", fs.opendirSync(ROOT, { encoding: "buffer" } as any));
show("sync default", fs.opendirSync(ROOT));
fs.opendir(ROOT, { encoding: "buffer" } as any, (err: any, dir: any) => {
  if (err) throw err;
  show("callback buffer", dir);
  fs.promises.opendir(ROOT, { encoding: "buffer" } as any).then((d: any) => {
    show("promise buffer", d);
    fs.rmSync(ROOT, { recursive: true, force: true });
  });
});
