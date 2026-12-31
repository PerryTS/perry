// parity-node-argv: --js-defer-import-eval
// A module requested by `import defer` and by `import` runs where the
// evaluating request stands, not where the deferred one does (#17436).
import { same } from "./fixtures/import_defer/both_phases.ts";
import { flush } from "./fixtures/import_defer/log.ts";

flush("order");
console.log(same);
