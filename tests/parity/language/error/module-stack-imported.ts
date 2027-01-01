// An error made while a dependency is evaluated has the frame of that dependency
// in its stack, and no frame of the module that imports it.
import { stack } from "./fixtures/module-stack-dependency.mts";
const frames = stack.split("\n").slice(1).filter(line => /\/(?:module-stack-dependency|module-stack-imported)\.(?:mts|ts)(?::\d+:\d+)?/.test(line));
console.log("source frames:", frames.map(line => line.includes("module-stack-dependency") ? "dependency" : "entry").join(" > "));
