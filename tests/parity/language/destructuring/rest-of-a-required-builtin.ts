// The rest of a built-in module leaves out the names taken before it.
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const { join, ...direct } = require("path");
console.log("join" in direct);
const path = require("path");
const { join: again, ...indirect } = path;
console.log("join" in indirect);
const { readFileSync: r, ["writeFileSync"]: w, ...fsr } = require("node:fs");
console.log("readFileSync" in fsr, "writeFileSync" in fsr, "statSync" in fsr, typeof r, typeof w);
const { platform, ...osr } = require("os");
console.log("platform" in osr, "arch" in osr);
const { posix: { join: pj, ...px }, ...pr } = require("path");
console.log("join" in px, "posix" in pr, "sep" in px);
let a: any, rest: any;
({ join: a, ...rest } = require("path"));
console.log("join" in rest, typeof a);
