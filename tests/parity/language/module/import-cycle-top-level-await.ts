// The cycle suspends on top-level await in two of its modules.
import { make } from "./fixtures/import_cycle/await_factory.ts";
console.log("main", JSON.stringify(make(9)), make(9).up());
