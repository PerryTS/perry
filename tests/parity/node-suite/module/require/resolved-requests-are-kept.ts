// Node looks a request up on disk once per directory of the asking module and
// keeps the answer (`Module._pathCache`): `require` and `require.resolve` of a
// file that is loaded need no file system. A request that found nothing is
// looked up again. `require.cache` decides whether the file is read again.
import { mkdirSync, mkdtempSync, realpathSync, renameSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";

const root = realpathSync(mkdtempSync(join(tmpdir(), "resolved-")));
const put = (name: string, value: unknown) => writeFileSync(join(root, name), JSON.stringify(value));
const show = (path: string) => path.replace(root, "ROOT");
const attempt = (run: () => unknown) => { try { return run(); } catch (error: any) { return error.code; } };
for (const dir of ["one", "two", "one/node_modules/pkg", "two/node_modules/pkg"]) mkdirSync(join(root, dir), { recursive: true });
const one = createRequire(join(root, "one/a.js"));
const sibling = createRequire(join(root, "one/b.js"));
const two = createRequire(join(root, "two/a.js"));

// The same request from different directories.
put("one/data.json", { from: "one" });
put("two/data.json", { from: "two" });
console.log(one("./data.json").from, two("./data.json").from, sibling("./data.json") === one("./data.json"));
console.log(one("../two/data.json") === two("./data"), one(join(root, "two/data.json")) === two("./data.json"));
put("one/node_modules/pkg/package.json", { name: "pkg", main: "./main.json" });
put("one/node_modules/pkg/main.json", { from: "pkg one" });
put("two/node_modules/pkg/index.json", { from: "pkg two" });
console.log(one("pkg").from, two("pkg").from, show(one.resolve("pkg")), show(two.resolve("pkg")));

// Replaced on disk: the loaded value stays until its cache entry goes.
const file = join(root, "one/data.json");
put("one/data.json", { from: "replaced" });
console.log(one("./data.json").from, one(file).from);
delete one.cache[file];
console.log(one("./data.json").from, one(file).from, sibling("./data.json") === one(file));

// Removed: still loaded, still resolved, by every spelling asked before.
unlinkSync(file);
console.log(one("./data.json").from, one(file).from, show(one.resolve("./data.json")), show(two.resolve(file)));
console.log("a new spelling", attempt(() => one.resolve("./../one/data.json")), attempt(() => one("./data")));
put("one/data.json", { from: "back" });
delete one.cache[file];
console.log(one("./data.json").from, attempt(() => one("./data").from));

// Not found is not kept.
console.log(attempt(() => one("./late.json")), attempt(() => one.resolve("./late.json")));
put("one/late.json", { from: "late" });
console.log(one("./late.json").from, show(one.resolve("./late.json")));

// A later file does not take over a request that is known.
put("one/thing.json", { from: "thing.json" });
console.log(show(one.resolve("./thing")));
writeFileSync(join(root, "one/thing"), "{}");
console.log(show(one.resolve("./thing")), show(two.resolve("../one/thing")));

// A link gives the real file, and keeps it when the link moves on.
put("one/first.json", { from: "first" });
put("one/second.json", { from: "second" });
const link = join(root, "one/link.json");
symlinkSync(join(root, "one/first.json"), link);
console.log(one("./link.json") === one("./first.json"), show(one.resolve(link)));
symlinkSync(join(root, "one/second.json"), link + ".new");
renameSync(link + ".new", link);
console.log(one("./link.json").from, show(one.resolve(link)), show(two.resolve("../one/link.json")));
delete one.cache[join(root, "one/first.json")];
console.log(one("./link.json").from);
rmSync(root, { recursive: true });
