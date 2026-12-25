// The time fields of a Stats, in a program that never names their class.
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { stat } from "node:fs/promises";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-stats-"));
const file = path.join(dir, "file");
fs.writeFileSync(file, "x");
fs.utimesSync(file, 1000, 2000);
const show = (name: string, s: any) => console.log(name, s.atime?.getTime(), s.mtime?.getTime(), typeof s.ctime, typeof s.birthtime);
show("statSync", fs.statSync(file));
show("bigint", fs.statSync(file, { bigint: true }));
show("promise", await stat(file));
fs.stat(file, (_error, s) => {
  show("callback", s);
  console.log(JSON.stringify({ mtime: s.mtime }).includes('"mtime":"1970-01-01T00:33:20.000Z"'));
  fs.rmSync(dir, { recursive: true });
});
