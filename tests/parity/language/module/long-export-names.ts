// Exports and module records under names longer than 64 bytes, read by names made at run time.
import { createRequire } from "node:module";
import * as esm from "./fixtures/long_export_names.mjs";
const late = (s: string): string => Array.from(s).reverse().reverse().join("");
const require = createRequire(import.meta.url);
const cjs = require("./fixtures/long_export_names.cjs");
const names = ["anExportedName_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghi", "an exported name with spaces that is longer than sixty-four bytes, as a string", "anExportedName_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghijklmnopqrstuvwxyz0123456789_abcdefghix"];
for (const [what, o] of [["namespace", esm], ["exports", cjs]] as [string, any][])
  for (const n of names) console.log(what, n.length, o[late(n)], late(n) in o, Object.hasOwn(o, late(n)), Reflect.get(o, late(n)));
for (const path of Object.keys(require.cache)) console.log(require.cache[late(path)] !== undefined, late(path) in require.cache, Object.hasOwn(require.cache, late(path)));
