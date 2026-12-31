// parity-node-argv: --js-defer-import-eval
// Every read of a deferred namespace whose module threw throws that same
// error, also in a program with top-level await (#17436).
import defer * as failed from "./fixtures/import_defer/throws.ts";
import { failed as exported } from "./fixtures/import_defer/throws_exports.ts";
import { caught } from "./fixtures/import_defer/errors.ts";
import { flush } from "./fixtures/import_defer/log.ts";

flush("before");
caught("read", () => (failed as any).value);
caught("again", () => (failed as any).value);
caught("keys", () => Object.keys(failed));
caught("exported", () => (exported as any).value);
flush("reads");
await import("./fixtures/import_defer/throws.ts").catch((e) => {
  caught("import", () => {
    throw e;
  });
});
flush("import");
caught("after", () => (failed as any).value);
flush("after");
