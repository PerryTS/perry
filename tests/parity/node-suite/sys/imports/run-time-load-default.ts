// A load of `node:sys` by a run-time name gives the object of the static import.
import sys from "node:sys";
import util from "node:util";

const name = process.argv[2] ?? "node:sys";
const namespace: any = await import(name);
console.log(namespace.default === sys, namespace.default === util);
console.log(process.getBuiltinModule(name as any) === (sys as any));
(sys as any).format = () => "replaced";
console.log(namespace.default.format("x"), util.format("x"));
