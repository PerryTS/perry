const path = require("node:path");
Object.assign(exports, { sep: path.sep });
module.exports = require("./other.cjs");
