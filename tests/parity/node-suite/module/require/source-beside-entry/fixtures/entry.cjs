exports.side = require("listed-side").a;
exports.late = () => require("listed-side").a;
const fn = require("listed-fn");
const Box = require("listed-class");
exports.shapes = [typeof fn, fn(), new Box().value(), require("listed-marked").default()];
exports.module = () => { const m = require("listed-module"); return [typeof m, m.named, m.default()]; };
exports.lateObject = () => require("listed-object");
