// A package of the project with an ES module source beside its CommonJS entry.
import entry from "./fixtures/entry.cjs";
console.log((entry as any).side, (entry as any).late());
console.log((entry as any).shapes.join());
console.log((entry as any).module().join());
