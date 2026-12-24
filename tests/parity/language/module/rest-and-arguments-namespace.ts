import * as ns from "./fixtures/rest_and_arguments_export/renamed.ts";
import { R } from "./fixtures/rest_and_arguments_export/hub.ts";
const m = new Map<string, number>([["a", 1]]);
console.log(ns.publicFetch(m, "a"));
console.log(ns.publicFetch(m, "a", 2, 3));
console.log(R.publicFetch(m, "a"));
console.log(R.publicFetch(m, "a", 2, 3));
