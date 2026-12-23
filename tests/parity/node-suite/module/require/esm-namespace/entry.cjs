"use strict";
const log = globalThis.requireEsmLog;
log("before", globalThis.loaded);
const lib = require("./lib.mjs");
log("after", globalThis.loaded, lib.a, typeof lib.default, lib.default());
const before = lib.count;
lib.bump();
log("live", before, lib.count);
const { a, default: main } = require("./lib.mjs");
log("destructured", a, main(), main === lib.default);
log("member", require("./lib.mjs").a, require("./lib.mjs") === lib);
log("named only", require("./named.mjs").only, "default" in require("./named.mjs"));
log("object default", require("./object-default.mjs").extra, require("./object-default.mjs").default.d);
log("number default", require("./number-default.mjs").extra, require("./number-default.mjs").default);
log("re-export", require("./reexport.mjs").renamed, require("./reexport.mjs").default === lib.default);

function inFunction() {
  return require("esm-pkg");
}
log("package in a function", inFunction().which, typeof inFunction().default);
let inTry;
try {
  inTry = require("esm-pkg").which;
} catch (error) {
  inTry = error.message;
}
log("package in try", inTry);
let inBranch = null;
if (lib.a) inBranch = require("esm-pkg");
log("package in a branch", inBranch.which, inBranch === inFunction());

require("./side.mjs");
require("./side.mjs");
log("side effects once, in order", globalThis.loaded);
log("json", require("./data.json").json);
log("builtin", require("node:path").posix.join("x", "y"), typeof require("fs").readFileSync);
const live = require("./live.cjs");
live.replace();
log("live exports of CommonJS", live.state, require("./live.cjs").state);
exports.done = lib;
