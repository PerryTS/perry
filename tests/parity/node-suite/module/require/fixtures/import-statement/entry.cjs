"use strict";
const conditional = require("conditional");
exports.which = conditional.which;
exports.kinds = [typeof module, typeof exports, typeof require].join();
const name = "./other" + ".cjs";
exports.computed = require(name).value;
exports.pending = [];
import("./target.mjs").then((namespace) => exports.pending.push(namespace.only));
import("conditional").then((namespace) => exports.pending.push(namespace.which));
