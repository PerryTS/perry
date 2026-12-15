exports.name = "a";
const b = require("./b.cjs");
exports.bName = b.name;
exports.bSawA = b.sawA;
