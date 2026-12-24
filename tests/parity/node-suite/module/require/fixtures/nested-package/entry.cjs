"use strict";
const top = require("nested-pkg");
function late() { return require("nested-plain"); }
let tried;
try { tried = require("nested-pkg").which; } catch (error) { tried = error.code; }
exports.seen = [typeof top, top.which, late()(), tried, top.plain === late()];
exports.imported = import("nested-pkg").then((m) => m.which);
exports.source = require("nested-source");
exports.side = require("nested-side").a;
const fn = require("nested-fn");
const Box = require("nested-class");
exports.shapes = [typeof fn, fn(), new Box().value(), require("nested-marked").default()];
exports.lateObject = () => require("nested-object");
