// parity-node-argv: --js-defer-import-eval
// An asynchronous module below an `import defer` runs before the importer's
// body, so it reads a class of the importer before its declaration (#17436).
import defer * as reader from "./fixtures/import_defer/awaits_class.ts";
import { flush, log } from "./fixtures/import_defer/log.ts";

flush("dependencies");
export class Late {
  static tag = "set";
}
log.push("entry=" + Late.tag);
flush("entry");
setTimeout(() => {
  log.push((reader as any).tag());
  flush("later");
}, 1);
