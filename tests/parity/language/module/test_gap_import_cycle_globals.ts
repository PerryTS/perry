// Module variables and static fields written before their module starts must
// survive the collections that run before it does.
import { size } from "./fixtures/import_cycle/globals.ts";
console.log("main", typeof size());
