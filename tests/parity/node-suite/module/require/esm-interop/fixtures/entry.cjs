"use strict";
const log = globalThis.requireEsmLog;
const interop = (m) => (m && m.__esModule ? m : { default: m });
const lib = require("./lib.mjs");
log("default", Object.keys(lib).join(), lib.__esModule, lib.name, lib.star);
log("mark", JSON.stringify(Object.getOwnPropertyDescriptor(lib, "__esModule")), Object.prototype.toString.call(lib));
log("interop", interop(lib).default(), interop(require("./named.mjs")).default.only);
lib.bump();
log("live", lib.count, lib === require("./lib.mjs"));
const named = require("./named.mjs");
log("no default", Object.keys(named).join(), "__esModule" in named);
const own = require("./own-mark.mjs");
log("own mark", Object.keys(own).join(), own.__esModule);
const star = require("./star-mark.mjs");
log("mark by star", Object.keys(star).join(), star.__esModule, star.default);
const create = require("./module-exports.mjs");
log("module.exports", typeof create, create(), create.version, create.other);
log("module.exports undefined", require("./undefined-exports.mjs"));
function inFunction() {
  const { default: Client, version, __esModule } = require("interop-pkg");
  return [new Client().kind(), version, __esModule].join();
}
log("package", inFunction());
exports.lib = lib;
