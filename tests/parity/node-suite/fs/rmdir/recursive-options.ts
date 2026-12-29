import * as fs from "node:fs";
import { rmdir as rmdirPromise } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

// @ts-ignore
process.emitWarning = function () {};

const PARENT = fs.mkdtempSync(join(tmpdir(), "perry_node_suite_fs_rmdir_recursive_options-"));
process.on("exit", () => fs.rmSync(PARENT, { recursive: true, force: true }));
const ROOT = join(PARENT, "root");

try {
  fs.rmdirSync(ROOT, { recursive: true });
} catch (err) {
  console.log("rmdirSync recursive error:", err?.code);
}

try {
  fs.rmdir(ROOT, { recursive: true }, () => {});
} catch (err) {
  console.log("rmdir callback recursive error:", err?.code);
}

try {
  await fs.promises.rmdir(ROOT, { recursive: true });
} catch (err) {
  console.log("rmdir promises recursive error:", err?.code);
}

try {
  await fs.promises.rmdir();
} catch (err) {
  console.log("rmdir promises missing path error:", err?.code);
}

try {
  await rmdirPromise();
} catch (err) {
  console.log("rmdir promises namespace missing path error:", err?.code);
}

fs.mkdirSync(ROOT);
fs.rmdirSync(ROOT, {});
console.log("rmdir empty options removed:", !fs.existsSync(ROOT));
