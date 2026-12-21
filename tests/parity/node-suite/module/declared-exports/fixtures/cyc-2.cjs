const one = require("./cyc-1.cjs");
exports.name = "two";
exports.sawOneName = one.name;
exports.sawOneDone = one.done;
