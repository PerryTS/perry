// R-IMPORT-CONST: a loader the compiler cannot see, reached by computed keys
// on the global object, starts the importer while its exporter is being
// evaluated. No code of the importer runs then, and the load throws (here a
// ReferenceError, in node ERR_REQUIRE_CYCLE_MODULE); a later load works.
import "./fixtures/import_const/hidden_load.ts";
import { HIDDEN_KEY, early } from "./fixtures/import_const/hidden_key.ts";
console.log("entry", HIDDEN_KEY, early);
import("./fixtures/import_const/hidden_user.ts").then((user) => {
  console.log("late", user.hiddenRead({ "hidden key": "found" }));
});
