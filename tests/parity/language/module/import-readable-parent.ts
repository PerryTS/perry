// @ts-nocheck
// As `import-emitter-parent.ts`, for a parent of `node:stream`.
import("./fixtures/import_class_parents/only_readable.mjs").then((m) => {
  console.log("inside", m.inside);
  for (const name of ["Plain", "Own", "Below", "Named", "default"]) {
    const value = new m[name]({ highWaterMark: 7, read() {} });
    console.log(name, typeof value.read, typeof value.on, value.readableHighWaterMark);
  }
});
