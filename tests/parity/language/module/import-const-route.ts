// R-IMPORT-CONST: a program without top-level await opens a route with
// `import()` while the module that declares the route's constant is still being
// evaluated, and another one later. Both routes work.
import "./fixtures/import_const/route_table.ts";
import { ROUTE_KEY, first } from "./fixtures/import_const/route_key.ts";
console.log("entry", ROUTE_KEY);
first
  .then((page: any) => console.log("first", page.render({ "route key": "found" })))
  .then(() => (globalThis as any).openRoute("late"))
  .then((page: any) => console.log("late", page.render({ "route key": "found" })));
