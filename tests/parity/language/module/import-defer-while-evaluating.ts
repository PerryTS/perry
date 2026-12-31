// parity-node-argv: --js-defer-import-eval
// A read of a deferred namespace throws a TypeError while its module, or a
// module that it requests, is being evaluated; nothing runs then (#17436).
import defer * as self from "./import-defer-while-evaluating.ts";
import "./fixtures/import_defer/reads_entry.ts";
import defer * as reader from "./fixtures/import_defer/reads_self.ts";
import defer * as above from "./fixtures/import_defer/above.ts";
import { flush } from "./fixtures/import_defer/log.ts";
import { read } from "./fixtures/import_defer/read.ts";

flush("dependencies");
read("entry", () => (self as any).value);
read("reader", () => (reader as any).value);
read("above", () => (above as any).value);
flush("entry");
export const value = 3;
setTimeout(() => {
  read("entry", () => (self as any).value);
  flush("later");
}, 1);
