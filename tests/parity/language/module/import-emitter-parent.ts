// @ts-nocheck
// `node:events` is used only by the module that `import()` names, so nothing
// else sets up `EventEmitter.prototype` for the class before it is made.
import("./fixtures/import_class_parents/only_emitter.mjs").then((m) => {
  console.log("inside", m.inside);
  for (const name of ["Plain", "Own", "Below", "Named", "default"]) {
    const value = new m[name]();
    let heard = 0;
    value.on?.("event", (x) => { heard += x; });
    value.emit?.("event", 3);
    console.log(name, typeof value.on, heard, value instanceof m[name]);
  }
});
