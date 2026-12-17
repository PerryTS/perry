exports.name = "one";
exports.done = false;
const two = require("./cyc-2.cjs");
exports.sawTwo = two.name;
exports.done = true;
