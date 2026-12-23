// The members of a namespace import and named imports are ESM cells: a write
// to the default object reaches them at syncBuiltinESMExports().
import def, { readFileSync } from "node:fs";
import * as ns from "node:fs";
import { syncBuiltinESMExports } from "node:module";

const missing = "/perry-no-such-file";
const attempt = (label: string, f: () => unknown) => {
  try {
    console.log(label, f());
  } catch (e: any) {
    console.log(label, e.code);
  }
};
const show = () => {
  attempt("default", () => def.readFileSync(missing));
  attempt("namespace", () => ns.readFileSync(missing));
  attempt("named", () => readFileSync(missing));
  console.log(ns.readFileSync === def.readFileSync, readFileSync === def.readFileSync);
};
(def as any).readFileSync = () => "replaced";
show();
syncBuiltinESMExports();
show();
