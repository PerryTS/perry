// `blocks` is the space a file takes, `blksize` the block size, and the null device
// is a character device for every kind of stat.
import * as fs from "node:fs";
import { devNull, tmpdir } from "node:os";
import { join } from "node:path";

const dir = fs.mkdtempSync(join(tmpdir(), "perry-stat-blocks-"));
for (const size of [0, 5000, 100_000]) {
  const file = join(dir, String(size));
  fs.writeFileSync(file, "x".repeat(size), { flush: true });
  const fd = fs.openSync(file, "r");
  for (const stats of [fs.statSync(file), fs.lstatSync(file), fs.fstatSync(fd)]) {
    console.log(size, stats.blocks, stats.blksize, stats.rdev, stats.isCharacterDevice());
  }
  fs.closeSync(fd);
}
const big = fs.statSync(join(dir, "5000"), { bigint: true });
console.log("bigint", big.blocks, big.blksize);
fs.rmSync(dir, { recursive: true, force: true });

const show = (label: string, stats: any) =>
  console.log(label, stats.isCharacterDevice(), stats.isFile(), stats.isDirectory(), stats.size, stats.mode, stats.rdev, stats.blksize, stats.blocks);
show("stat", fs.statSync(devNull));
show("lstat", fs.lstatSync(devNull));
show("bigint", fs.statSync(devNull, { bigint: true }));
const nul = fs.openSync(devNull, "r");
show("fstat", fs.fstatSync(nul));
fs.closeSync(nul);
show("promise", await fs.promises.stat(devNull));
fs.stat(devNull, (error, stats) => show(`callback ${error}`, stats));
