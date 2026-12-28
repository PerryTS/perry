// Module._load drops a module whose body throws: the next require runs it again.
const attempt = (label, load) => {
  try {
    console.log(label, JSON.stringify(load()));
  } catch (e) {
    console.log(label, "threw", typeof e, e && e.message ? e.message : e);
  }
};

const key = require.resolve("./fixtures/throws/once.cjs");
const once = () => require("./fixtures/throws/once.cjs");
attempt("once 1", once);
console.log("cache", key in require.cache, require.cache[key] === undefined);
console.log("children", module.children.length);
attempt("once 2", once);
attempt("once 3", once);
console.log("cache", require.cache[key].loaded, require.cache[key].exports === once());
console.log("children", module.children.filter((m) => m.id === key).length);

for (let i = 1; i <= 4; i++) attempt("falsy " + i, () => require("./fixtures/throws/falsy.cjs"));
for (let i = 1; i <= 4; i++) attempt("nested " + i, () => require("./fixtures/throws/outer.cjs"));
console.log("runs", globalThis.__doneRuns, globalThis.__outerRuns, globalThis.__innerRuns);

attempt("cycle", () => require("./fixtures/throws/cycle-a.cjs"));
console.log("runs", globalThis.__aRuns, globalThis.__bRuns);

const handed = () => require("./fixtures/throws/handed.cjs");
attempt("handed 1", handed);
attempt("handed 2", handed);
const [first, second] = require("./fixtures/throws/peer.cjs").list;
console.log("two instances", first === second, second === handed(), first.end, second.end);
console.log("own variables", first.next(), first.next(), second.next());

console.log("one", JSON.stringify(require("./fixtures/throws/via-one.cjs")));
console.log("two", JSON.stringify(require("./fixtures/throws/via-two.cjs")));

const reloaded = () => require("./fixtures/throws/reloaded.cjs");
attempt("reload 1", reloaded);
delete require.cache[require.resolve("./fixtures/throws/reloaded.cjs")];
attempt("reload 2", reloaded);
attempt("reload 3", reloaded);

// An import keeps the first failure, of an ES module and of a CommonJS one.
(async () => {
  let kept;
  for (let i = 1; i <= 2; i++) {
    for (const load of [
      () => import("./fixtures/throws/failed.mjs"),
      () => import("./fixtures/throws/imported.cjs"),
    ]) {
      try {
        await load();
        console.log("import", i, "loaded");
      } catch (e) {
        console.log("import", i, e.message, kept === undefined ? "" : kept.includes(e));
        (kept ||= []).push(e);
      }
    }
  }
})();
