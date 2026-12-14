// R-IMPORT-CONST: importers loaded by `import()`, exporters that await or
// throw, and a worker's own copy of the modules.
import { Worker } from "node:worker_threads";
console.log("entry");
const lazy = await import("./fixtures/import_const/lazy_user.ts");
console.log("lazy", lazy.lazyRead({ args: 5 }));
const later = await import("./fixtures/import_const/awaits_user.ts");
console.log("awaits", later.readAfter({ "after await": "found" }));
for (let i = 0; i < 2; i++) {
  try {
    await import("./fixtures/import_const/throws_user.ts");
    console.log("unreachable");
  } catch (e) {
    console.log("failed", (e as Error).message, typeof (globalThis as any).leaked);
  }
}
const back = await import("./fixtures/import_const/back_a.ts");
console.log("back", await back.again(), back.BACK);
const worker = new Worker(new URL("./fixtures/import_const/worker.ts", import.meta.url));
worker.on("message", (m) => console.log("worker", JSON.stringify(m)));
worker.on("exit", (code) => console.log("exit", code));
