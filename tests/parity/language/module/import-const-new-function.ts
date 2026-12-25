// R-IMPORT-CONST: code made at run time reaches the loader through the process
// object while the exporter is being evaluated. The importer may not run then:
// it would print a constant whose declaration has not run.
import { NEW_FUNCTION_KEY, early } from "./fixtures/import_const/new_function_key.ts";
console.log("entry", NEW_FUNCTION_KEY, early);
import("./fixtures/import_const/new_function_user.ts").then((user) => {
  console.log("late", user.newFunctionRead({ "new function key": "found" }));
});
