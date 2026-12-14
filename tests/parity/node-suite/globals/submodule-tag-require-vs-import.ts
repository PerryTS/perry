// A node submodule read through require() has no @@toStringTag (Node's
// CommonJS object); its ESM namespace has "Module". process.permission
// exists only under --permission. Facts must not claim either way.
import { createRequire } from "node:module";
import * as tp from "node:timers/promises";
import * as fsp from "node:fs/promises";
const require = createRequire(import.meta.url);
for (const [k, ns] of [["timers/promises", tp], ["fs/promises", fsp]] as [string, any][]) {
  const r: any = require("node:" + k);
  console.log(k, String(r[Symbol.toStringTag]), String(ns[Symbol.toStringTag]));
  console.log(k, Object.prototype.toString.call(r), Object.prototype.toString.call(ns));
}
const r2: any = require("node:timers/promises");
if (r2[Symbol.toStringTag] !== undefined) console.log("req-tagged"); else console.log("req-untagged");
if ((tp as any)[Symbol.toStringTag] === "Module") console.log("imp-module"); else console.log("imp-other");
const p: any = process;
if (p.permission !== undefined) console.log("perm-present", typeof p.permission.has); else console.log("perm-absent");
