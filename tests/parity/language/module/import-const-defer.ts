// parity-node-argv: --js-defer-import-eval
// R-IMPORT-CONST: `import defer` is an edge like any other. A deferred
// importer evaluates after its exporter; on a cycle it is not ready while the
// exporter runs.
import defer * as user from "./fixtures/import_const/defer_user.ts";
import { DEFER_KEY, tried } from "./fixtures/import_const/defer_key.ts";
console.log("entry", DEFER_KEY, tried);
console.log(user.deferRead({ "defer key": "found" }));
