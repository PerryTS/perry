// parity-node-argv: --js-defer-import-eval
// `import defer` evaluates the modules with top-level await below its target
// together with the importer, in request order, and the target itself at the
// first read (#17436).
import defer * as target from "./fixtures/import_defer/imports_awaits.ts";
import "./fixtures/import_defer/plain.ts";
import defer * as direct from "./fixtures/import_defer/awaits.ts";
import defer * as last from "./fixtures/import_defer/last.ts";
import { flush } from "./fixtures/import_defer/log.ts";

flush("before");
console.log((target as any).value);
flush("target");
console.log((direct as any).value);
flush("direct");
console.log((last as any).value);
flush("last");
console.log((target as any).value, (target as any).missing);
flush("again");
