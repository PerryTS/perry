// R-IMPORT-CONST: a CommonJS module between exporter and importer closes a
// cycle with `require`, and the importer must not answer for a `const` that
// has no value yet.
import { REQ_KEY, early } from "./fixtures/import_const/req_key.ts";
import back from "./fixtures/import_const/req_back.cjs";
console.log("entry", REQ_KEY, early);
console.log("late", back.load({ "req key": "found" }));
