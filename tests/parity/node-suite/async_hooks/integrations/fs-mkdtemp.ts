import { AsyncLocalStorage } from "node:async_hooks";
import { mkdtemp, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
const prefix = join(tmpdir(), "perry-async-hooks-mkdtemp-");
const storage = new AsyncLocalStorage<string>();
const made = await storage.run(
  "fs-mkdtemp",
  () =>
    new Promise<string>((resolve, reject) => {
      mkdtemp(prefix, (error, path) => {
        console.log("fs.mkdtemp store:", storage.getStore());
        if (error) return reject(error);
        resolve(path);
      });
    }),
);
console.log(
  "fs.mkdtemp prefix:",
  made.startsWith(prefix),
);
rmSync(made, { recursive: true, force: true });
console.log("fs.mkdtemp outside:", String(storage.getStore()));
