const data = require("./data");
const other = require("./other");
const script = require("./script");
const folder = require("./folder");
exports.seen = [data.from, other.from, script.from, folder.from, require("./data.cjs").from];
exports.late = () => require("./data").from;
exports.load = (name) => require(name); // keeps the module loader in the program
