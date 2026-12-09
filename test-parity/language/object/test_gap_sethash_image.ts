// @ts-nocheck
// SETHASH: a realm-image Set (compiler-built index) probed with literal, built, sliced and
// inline/heap strings; misses; runtime Sets and a Map built from its hits, probed back.
const f = process.allowedNodeEnvironmentFlags;
const probes = ["--inspect", "--abort-on-uncaught-exception", "--allow-fs-read", "--cpu-prof",
  "--max-old-space-size", "--stack-trace-limit", "--title", "--zero-fill-buffers", "--no-such-flag",
  "--", "", "-", "--inspec", "--inspectx"];
for (const p of probes) console.log(JSON.stringify(p), f.has(p));
const built = ["--", "allow", "-", "fs", "-", "read"].join("");
console.log(f.has(built), f.has("--allow-fs-readX".slice(0, 15)), f.has("x--cpu-prof".slice(1)));
const known = probes.filter((p) => f.has(p));
const copy = new Set(known);
for (let i = 0; i < 20; i++) copy.add("--pad-" + i);
let same = 0;
for (const k of known) if (copy.has(k) && copy.has(k.split("").join("")) && f.has(k.split("").join(""))) same++;
console.log(known.length, same === known.length);
copy.add("--extra-flag"); copy.delete("--inspect");
console.log(copy.has("--extra-flag"), copy.has("--inspect"), copy.has("--cpu-prof"), f.has("--extra-flag"), f.has("--inspect"));
const back = [...copy].filter((k) => f.has(k));
console.log(back.length, back.includes("--inspect"), back.includes("--allow-fs-read"));
const m = new Map();
for (const k of known) m.set(k, k.length);
let mh = 0;
for (const k of copy) if (m.has(k) && f.has(k)) mh++;
console.log(m.size, mh, m.get("--cpu-prof"));
