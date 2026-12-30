// parity-node-argv: --experimental-sqlite
// A loaded extension is native code and can call setenv itself. A name that
// was read before must answer the value the extension wrote.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";

// Without a C compiler and setenv, as on Windows, there is nothing to load.
if (process.platform === "win32") process.exit(0);

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "perry-sqlite-setenv-"));
const source = path.join(dir, "ext.c");
const library = path.join(dir, "ext.so");
fs.writeFileSync(
  source,
  `#include <stdlib.h>
int sqlite3_extension_init(void *db, char **error, const void *api) {
  (void)db; (void)error; (void)api;
  return setenv("PERRY_EXT_VALUE", "native", 1);
}
`,
);
execFileSync("cc", ["-shared", "-fPIC", "-o", library, source]);

process.env["PERRY_EXT_" + "VALUE"] = "script";
const read = () => process.env.PERRY_EXT_VALUE;
for (let i = 0; i < 5; i++) read();
console.log("before", read());
const db = new DatabaseSync(":memory:", { allowExtension: true });
db.loadExtension(library);
console.log("after", read(), process.env["PERRY_EXT_" + "VALUE"]);
db.close();
fs.rmSync(dir, { recursive: true, force: true });
