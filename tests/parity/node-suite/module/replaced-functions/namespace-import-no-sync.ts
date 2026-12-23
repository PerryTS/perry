import def from "node:fs";
import * as ns from "node:fs";

const before = def.readFileSync;
(def as any).readFileSync = () => "replaced";
console.log(def.readFileSync("/perry-no-such-file"));
try {
  ns.readFileSync("/perry-no-such-file");
} catch (e: any) {
  console.log(e.code);
}
console.log(ns.readFileSync === before, ns.readFileSync === def.readFileSync);
