const a = require("./a.cjs");
exports.name = "b";
exports.sawA = a.name + ":" + (Object.keys(a).includes("bName") ? "done" : "partial");
